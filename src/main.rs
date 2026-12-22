//! ovoz-matn: Uzbek, Russian and English speech to text over HTTP. Settings and API: README.md.
//!
//! The shape of the server and of live text follows uz-stt (Ma'ruf Sheraliyev, github.com/mfs1011/uz-stt, and
//! github.com/udev-21/uz-stt), GPL-3.0-or-later.

mod audio;
mod engine;
mod text;

use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering::SeqCst};
use std::time::{Duration, Instant};

use axum::Router;
use axum::extract::ws::{Message, WebSocket, WebSocketUpgrade};
use axum::extract::{DefaultBodyLimit, FromRequest, Multipart, Request, State};
use axum::http::{HeaderMap, StatusCode, header};
use axum::middleware::{self, Next};
use axum::response::{Html, IntoResponse, Json, Response};
use axum::routing::{get, post};
use futures_util::{SinkExt, StreamExt};
use serde::Deserialize;
use serde_json::{Value, json};
use tokio::sync::Semaphore;

use engine::{Engine, Lang, RATE, Said, Script};

struct App {
    engine: Engine,
    key: Option<String>,
    script: Script,
    longest: usize,
    slots: Arc<Semaphore>,
    lives: Arc<Semaphore>,
    waiting: AtomicUsize,
    queue: usize,
}

struct Refusal(StatusCode, &'static str, String);

impl IntoResponse for Refusal {
    fn into_response(self) -> Response {
        let kind = if self.0.is_server_error() { "server_error" } else { "invalid_request_error" };
        let mut r = (self.0, Json(json!({ "error": { "message": self.2, "type": kind, "code": self.1 } }))).into_response();
        if self.0 == StatusCode::SERVICE_UNAVAILABLE {
            r.headers_mut().insert(header::RETRY_AFTER, "5".parse().unwrap());
        }
        r
    }
}

fn wrong(code: &'static str, message: impl Into<String>) -> Refusal {
    Refusal(StatusCode::BAD_REQUEST, code, message.into())
}

/// A setting from the environment. One that cannot be read stops the start: a typo must not pass for the default.
fn env<T: std::str::FromStr>(key: &str, default: T) -> T {
    match std::env::var(key) {
        Ok(v) if !v.is_empty() => v.parse().unwrap_or_else(|_| panic!("{key}: cannot read {v:?}")),
        _ => default,
    }
}

#[tokio::main]
async fn main() {
    let threads: usize = env("THREADS", 4);
    let home: String = env("HOME_LANGUAGE", "uz".into());
    let script: String = env("SCRIPT", "latin".into());
    let key: String = env("API_KEY", String::new());
    let megabytes: usize = env("MAX_MB", 100);
    let models: PathBuf = env("MODELS_DIR", "models".into());
    let (host, port): (String, u16) = (env("HOST", "127.0.0.1".into()), env("PORT", 8300));
    let home = Lang::parse(&home).expect("HOME_LANGUAGE: uz, ru or en");
    let engine = Engine::load(&models, threads, home).unwrap_or_else(|e| {
        eprintln!("models do not load from {}: {e}\nrun first: sh scripts/models.sh", models.display());
        std::process::exit(1)
    });
    let app = Arc::new(App {
        engine,
        key: (!key.is_empty()).then_some(key),
        script: Script::parse(&script).expect("SCRIPT: latin, new-latin, cyrillic or mixed"),
        longest: env("MAX_SECONDS", 1800),
        slots: Arc::new(Semaphore::new(env("CONCURRENCY", 1usize).max(1))),
        lives: Arc::new(Semaphore::new(env("MAX_LIVE", 4))),
        waiting: AtomicUsize::new(0),
        queue: env("MAX_QUEUE", 16),
    });
    let open = app.key.is_none();
    let router = Router::new()
        .route("/v1/audio/transcriptions", post(transcribe))
        .layer(DefaultBodyLimit::max(megabytes << 20))
        .layer(middleware::from_fn_with_state(app.clone(), guard))
        .route("/v1/live", get(live))
        .route("/health", get(health))
        .route("/", get(|| async { Html(include_str!("../static/index.html")) }))
        .with_state(app);
    let listener = tokio::net::TcpListener::bind((host.as_str(), port)).await.unwrap_or_else(|e| panic!("cannot listen on {host}:{port}: {e}"));
    println!("ready: http://{host}:{port}, {threads} threads{}", if open { ", no API_KEY: anyone who reaches this address may use it" } else { "" });
    axum::serve(listener, router).with_graceful_shutdown(stop()).await.unwrap();
}

async fn stop() {
    #[cfg(unix)]
    {
        let mut term = tokio::signal::unix::signal(tokio::signal::unix::SignalKind::terminate()).unwrap();
        tokio::select! { _ = term.recv() => {}, _ = tokio::signal::ctrl_c() => {} }
    }
    #[cfg(not(unix))]
    let _ = tokio::signal::ctrl_c().await;
    // live talks may never end by themselves
    tokio::spawn(async {
        tokio::time::sleep(Duration::from_secs(8)).await;
        std::process::exit(0)
    });
}

async fn health(State(app): State<Arc<App>>) -> Json<Value> {
    Json(json!({ "ok": true, "languages": ["uz", "ru", "en"], "waiting": app.waiting.load(SeqCst), "key": app.key.is_some() }))
}

/// The same time for every wrong key.
fn same(a: &str, b: &str) -> bool {
    a.len() == b.len() && a.bytes().zip(b.bytes()).fold(0, |d, (x, y)| d | (x ^ y)) == 0
}

async fn guard(State(app): State<Arc<App>>, headers: HeaderMap, req: Request, next: Next) -> Response {
    let given = headers.get(header::AUTHORIZATION).and_then(|v| v.to_str().ok()).and_then(|v| v.strip_prefix("Bearer ")).unwrap_or("");
    match &app.key {
        Some(k) if !same(k, given) => Refusal(StatusCode::UNAUTHORIZED, "invalid_api_key", "wrong or missing API key".into()).into_response(),
        _ => next.run(req).await,
    }
}

/// What the caller may choose; the names are OpenAI's, `script` and `beam` are ours.
struct Ask {
    lang: Option<Lang>,
    script: Script,
    beam: usize,
    hint: String,
    format: String,
}

impl Ask {
    fn new(app: &App) -> Ask {
        Ask { lang: None, script: app.script, beam: 4, hint: String::new(), format: "json".into() }
    }

    fn set(&mut self, name: &str, value: &str) -> Result<(), Refusal> {
        match name {
            "language" if value.is_empty() || value == "auto" => self.lang = None,
            "language" => self.lang = Some(Lang::parse(value).ok_or_else(|| wrong("bad_language", "language: uz, ru, en or auto"))?),
            "script" if value.is_empty() => {}
            "script" => self.script = Script::parse(value).ok_or_else(|| wrong("bad_script", "script: latin, new-latin, cyrillic or mixed"))?,
            "beam" => self.beam = value.parse().ok().filter(|b| (1..=8).contains(b)).ok_or_else(|| wrong("bad_beam", "beam: 1 to 8"))?,
            "response_format" if ["json", "text", "verbose_json", "srt", "vtt"].contains(&value) => self.format = value.into(),
            "response_format" => return Err(wrong("bad_format", "response_format: json, text, verbose_json, srt or vtt")),
            "prompt" => self.hint = value.chars().take(2000).collect(),
            _ => {} // model, temperature...: OpenAI's clients send them, they mean nothing here
        }
        Ok(())
    }
}

/// A form as OpenAI's clients send it, or the bare sound with the choices in the query string.
async fn read(app: &App, req: Request) -> Result<(Ask, Vec<u8>), Refusal> {
    let mut ask = Ask::new(app);
    let big = |e: StatusCode, m: String| if e == StatusCode::PAYLOAD_TOO_LARGE { Refusal(e, "too_big", "the file is too big".into()) } else { wrong("bad_request", m) };
    let form = req.headers().get(header::CONTENT_TYPE).is_some_and(|v| v.as_bytes().starts_with(b"multipart/form-data"));
    let mut sound = Vec::new();
    if form {
        let mut form = Multipart::from_request(req, &()).await.map_err(|e| wrong("bad_request", e.body_text()))?;
        while let Some(field) = form.next_field().await.map_err(|e| big(e.status(), e.body_text()))? {
            let name = field.name().unwrap_or("").to_string();
            if name == "file" {
                sound = field.bytes().await.map_err(|e| big(e.status(), e.body_text()))?.to_vec();
            } else {
                ask.set(&name, &field.text().await.map_err(|e| big(e.status(), e.body_text()))?)?;
            }
        }
    } else {
        let query = axum::extract::Query::<Vec<(String, String)>>::try_from_uri(req.uri()).map_err(|e| wrong("bad_request", e.body_text()))?;
        for (name, value) in &query.0 {
            ask.set(name, value)?;
        }
        sound = axum::body::Bytes::from_request(req, &()).await.map_err(|e| big(e.status(), e.body_text()))?.to_vec();
    }
    if sound.is_empty() {
        return Err(wrong("no_file", "send the recording as the form field \"file\" or as the request body"));
    }
    Ok((ask, sound))
}

/// Counts a request in the queue for as long as it lives.
struct Waiting<'a>(&'a AtomicUsize);

impl Drop for Waiting<'_> {
    fn drop(&mut self) {
        self.0.fetch_sub(1, SeqCst);
    }
}

/// Tells the work to stop when the caller goes away (axum drops the handler then).
struct Caller(Arc<AtomicBool>);

impl Drop for Caller {
    fn drop(&mut self) {
        self.0.store(true, SeqCst);
    }
}

async fn transcribe(State(app): State<Arc<App>>, req: Request) -> Result<Response, Refusal> {
    let (ask, sound) = read(&app, req).await?;
    let place = Waiting(&app.waiting);
    if app.waiting.fetch_add(1, SeqCst) >= app.queue + app.slots.available_permits() {
        return Err(Refusal(StatusCode::SERVICE_UNAVAILABLE, "busy", "too many recordings are waiting, try again later".into()));
    }
    let slot = app.slots.clone().acquire_owned().await.unwrap();
    drop(place);
    let start = Instant::now();
    let pcm = audio::decode(&sound, app.longest).await.map_err(|e| match e {
        audio::Bad::NotSound => wrong("not_sound", "no sound found in the file"),
        audio::Bad::TooLong => Refusal(StatusCode::PAYLOAD_TOO_LARGE, "too_long", format!("the recording is longer than {} s", app.longest)),
        audio::Bad::Server(e) => {
            eprintln!("decode: {e}");
            Refusal(StatusCode::INTERNAL_SERVER_ERROR, "server_error", "the recording could not be read here".into())
        }
    })?;
    drop(sound);
    let seconds = pcm.len() as f32 / RATE as f32;
    let gone = Arc::new(AtomicBool::new(false));
    let caller = Caller(gone.clone());
    let (lang, script, beam, hint, worker) = (ask.lang, ask.script, ask.beam, ask.hint, app.clone());
    let heard = tokio::task::spawn_blocking(move || {
        let _slot = slot; // the place is free only when the work is over, also when the caller has left
        worker.engine.hear(&pcm, lang, script, beam, &hint, || !gone.load(SeqCst))
    })
    .await
    .map_err(|_| Refusal(StatusCode::INTERNAL_SERVER_ERROR, "server_error", "the recognizer failed on this recording".into()))?;
    drop(caller);
    let took = start.elapsed().as_secs_f32();
    // never what was said: a log is no place for it
    println!("{seconds:.1} s of sound in {took:.2} s, {}", heard.lang.map_or("nobody speaks", Lang::code));
    let words = &heard.words;
    let plain = |kind: &'static str, body: String| ([(header::CONTENT_TYPE, kind)], body).into_response();
    Ok(match ask.format.as_str() {
        "text" => plain("text/plain; charset=utf-8", text::join(words) + "\n"),
        "srt" => plain("application/x-subrip; charset=utf-8", text::srt(&text::segments(words))),
        "vtt" => plain("text/vtt; charset=utf-8", text::vtt(&text::segments(words))),
        "verbose_json" => Json(json!({
            "task": "transcribe",
            "language": heard.lang.map(Lang::code),
            "duration": round(seconds),
            "text": text::join(words),
            "words": words,
            "segments": text::segments(words),
            "languages": heard.parts.iter().map(|p| json!({ "start": round(p.0), "end": round(p.1), "language": p.2.code() })).collect::<Vec<_>>(),
            "processing_seconds": round(took),
        }))
        .into_response(),
        _ => Json(json!({ "text": text::join(words), "language": heard.lang.map(Lang::code) })).into_response(),
    })
}

fn round(x: f32) -> f64 {
    (x as f64 * 100.0).round() / 100.0
}

#[derive(Deserialize, Default)]
#[serde(default)]
struct Hello {
    key: String,
    language: String,
    script: String,
}

/// Live text. The first message is JSON ({"key", "language", "script"}, all optional), then 16 kHz mono 16-bit sound
/// in binary messages, then the text "stop". Back come {"type": "language" | "final" | "partial" | "done" | "error"}.
async fn live(ws: WebSocketUpgrade, State(app): State<Arc<App>>) -> Response {
    ws.max_message_size(1 << 20).on_upgrade(|socket| talk(socket, app))
}

/// Waits for the other side's goodbye, so that it sees a proper end and not a broken line.
async fn goodbye(mut incoming: impl futures_util::Stream<Item = Result<Message, axum::Error>> + Unpin) {
    let _ = tokio::time::timeout(Duration::from_secs(2), async { while let Some(Ok(_)) = incoming.next().await {} }).await;
}

async fn refuse(mut socket: WebSocket, code: &str, message: &str) {
    let _ = socket.send(Message::Text(json!({ "type": "error", "code": code, "message": message }).to_string().into())).await;
    let _ = socket.send(Message::Close(None)).await;
    goodbye(socket).await;
}

async fn talk(mut socket: WebSocket, app: Arc<App>) {
    let hello = match tokio::time::timeout(Duration::from_secs(10), socket.recv()).await {
        Ok(Some(Ok(Message::Text(t)))) => serde_json::from_str::<Hello>(&t).ok(),
        _ => None,
    };
    let Some(hello) = hello else {
        return refuse(socket, "bad_request", "the first message must be JSON settings").await;
    };
    if app.key.as_ref().is_some_and(|k| !same(k, &hello.key)) {
        return refuse(socket, "invalid_api_key", "wrong or missing API key").await;
    }
    let mut ask = Ask::new(&app);
    if let Err(e) = ask.set("language", &hello.language).and_then(|_| ask.set("script", &hello.script)) {
        return refuse(socket, e.1, &e.2).await;
    }
    let Ok(place) = app.lives.clone().try_acquire_owned() else {
        return refuse(socket, "busy", "too many live talks, try again later").await;
    };
    // bounded: a caller that sends faster than we hear waits, the memory does not grow
    let (sound_in, mut sound) = tokio::sync::mpsc::channel::<Vec<f32>>(64);
    let (said_in, mut said) = tokio::sync::mpsc::unbounded_channel::<Said>();
    let longest = app.longest * RATE;
    let worker = tokio::task::spawn_blocking(move || {
        let _place = place;
        let mut live = app.engine.live(ask.lang, ask.script, ask.beam);
        let mut heard = 0;
        while let Some(pcm) = sound.blocking_recv() {
            heard += pcm.len();
            for s in live.push(&pcm) {
                let _ = said_in.send(s);
            }
            if heard > longest {
                break;
            }
        }
        for s in live.finish() {
            let _ = said_in.send(s);
        }
    });
    let (mut out, mut incoming) = socket.split();
    let writer = tokio::spawn(async move {
        while let Some(s) = said.recv().await {
            let m = match s {
                Said::Language(l) => json!({ "type": "language", "language": l.code() }),
                Said::Final(w) => json!({ "type": "final", "text": text::join(&w), "words": w }),
                Said::Partial(w) => json!({ "type": "partial", "text": text::join(&w) }),
            };
            if out.send(Message::Text(m.to_string().into())).await.is_err() {
                return;
            }
        }
        let _ = out.send(Message::Text(json!({ "type": "done" }).to_string().into())).await;
        let _ = out.close().await;
    });
    // a silent line is dropped after a minute, or closed talks would hold their places for ever
    while let Ok(Some(Ok(m))) = tokio::time::timeout(Duration::from_secs(60), incoming.next()).await {
        match m {
            Message::Binary(b) => {
                let pcm = b.chunks_exact(2).map(|b| i16::from_le_bytes([b[0], b[1]]) as f32 / 32768.0).collect();
                if sound_in.send(pcm).await.is_err() {
                    break;
                }
            }
            Message::Text(t) if t.as_str() == "stop" => break,
            Message::Close(_) => break,
            _ => {}
        }
    }
    drop(sound_in);
    let _ = worker.await;
    let _ = writer.await;
    goodbye(incoming).await;
}
