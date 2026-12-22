# ovoz-matn

Speech to text for **Uzbek, Russian and English** in one small server. It finds the language by itself, also when it
changes in the middle of a recording. It runs on an ordinary processor, needs no internet once installed, and keeps
neither the sound nor the text.

- Files of any common format, and live text while someone speaks
- The same API as OpenAI's `audio/transcriptions`, so existing clients work with a new address
- Uzbek in Latin (sh ch oʻ gʻ), new Latin (ş ç ö ğ) or Cyrillic
- Times for every word, subtitles in SRT and VTT
- About 0.3 GB of memory for short recordings, 0.5 GB for a 28-minute one

## Start

```bash
docker compose up -d --build
```

Open <http://localhost:8300>. Without Docker you need [Rust](https://rustup.rs) and `ffmpeg`:

```bash
sh scripts/models.sh && cargo build --release && ./target/release/ovoz-matn
```

## Use

```bash
curl -F file=@voice.ogg http://localhost:8300/v1/audio/transcriptions
# {"language":"uz","text":"Ko'pchilik ularni dinozavrlar deb o'ylamaydi, ..."}
```

```python
from openai import OpenAI
client = OpenAI(base_url="http://localhost:8300/v1", api_key="your API_KEY, or anything if none is set")
print(client.audio.transcriptions.create(model="any", file=open("voice.ogg", "rb")).text)
```

| Field | Values |
|---|---|
| `file` | the recording; or send it as the request body and the other fields in the address |
| `language` | `auto` (default), `uz`, `ru`, `en` |
| `script` | how Uzbek is written: `latin`, `new-latin`, `cyrillic`, `mixed` (Russian words inside it in Cyrillic) |
| `response_format` | `json`, `text`, `srt`, `vtt`, `verbose_json` (words, sentences, the language of each part) |
| `prompt` | words to expect, such as names and goods |
| `beam` | 1 (fastest) to 8, 4 by default |

An error is `{"error": {"code", "message", "type"}}` with the code `not_sound`, `no_file`, `too_long`, `too_big`, `busy`,
`invalid_api_key`, `bad_language`, `bad_script`, `bad_format`, `bad_beam` or `server_error`.

**Live text:** WebSocket `/v1/live`. Send JSON `{"key", "language", "script"}` (all optional), then 16 kHz mono 16-bit
sound in binary messages, then the text `stop`. You get `language`, `partial` (may still change), `final`, `done` and
`error` messages. The language is found once, from the first two seconds of speech.

## Settings

| Variable | Default | |
|---|---|---|
| `API_KEY` | none | asked of every caller when set. **Set it before opening the server to others**, and put HTTPS in front |
| `HOST`, `PORT` | `127.0.0.1`, `8300` | |
| `HOME_LANGUAGE` | `uz` | taken when a short phrase could be anything |
| `SCRIPT` | `latin` | |
| `THREADS`, `CONCURRENCY` | 4, 1 | threads for one recording; recordings at the same time |
| `MAX_QUEUE`, `MAX_LIVE` | 16, 4 | |
| `MAX_SECONDS`, `MAX_MB` | 1800, 100 | |

## How good it is

Measured through this server on 22 December 2026, the language found by itself, 4 threads of an
Apple M5 laptop. Fewer wrong words is better.

| Recordings | Clips | Wrong words | Language right | Speed |
|---|---|---|---|---|
| Uzbek, real Telegram voice messages ([meetkai](https://huggingface.co/datasets/meetkai/uzbek-asr-eval)) | 600 | 18.7% | 598, 2 heard as silence | 65× |
| Uzbek, free talk ([rustam1221](https://huggingface.co/datasets/rustam1221/uzbek-asr-benchmark-spontaneous)) | 77 | 7.5% | 77 | 77× |
| Uzbek, read aloud (FLEURS) | 80 | 7.7% | 80 | 70× |
| Russian, read aloud (FLEURS) | 150 | 5.2% | 149 | 94× |
| English, read aloud (FLEURS) | 114 | 7.8% | 113 | 91× |

What to keep in mind:

- Real voice messages are much harder than reading aloud: about one word in five is wrong. Do not let money or orders
  depend on the text without a person's look.
- The rule for choosing a language was tuned on half of the Telegram, Russian and English clips. On the other half all
  125 Russian and English clips were right.
- The Uzbek model's makers do not list every recording it learned from, so public test sets may flatter it.
- In a noisy place, on a phone line and in dialects it was not measured.

Your own test: `python3 scripts/bench.py http://localhost:8300 uz list.tsv`, a line per clip: `file<TAB>what was said`.

## Work on it

`cargo test` checks the rules, `node scripts/check.mjs http://localhost:8300` checks a running server.

## Whose work

The recognizers are [tinyasr](https://github.com/dkaraush/tinyasr) by dkaraush; the server follows
[uz-stt](https://github.com/mfs1011/uz-stt) by Ma'ruf Sheraliyev. This project adds Russian and English, finding the
language, the OpenAI-shaped API, keys and limits. Everything is in [NOTICE.md](NOTICE.md).

Licence: **GPL-3.0-or-later**. You may use it for money and change it; if you hand the program to others, hand them
your source too.
