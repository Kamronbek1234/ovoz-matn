//! Which language is spoken, and the words. Two recognizers (Uzbek; Russian and English) and one language detector.

use std::path::Path;

use tinyasr::{Models, Options, Session, Transcription, lid};

use crate::text::{Word, common_latin};

pub const RATE: usize = tinyasr::SAMPLE_RATE as usize;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Lang {
    Uz,
    Ru,
    En,
}

impl Lang {
    pub fn code(self) -> &'static str {
        match self {
            Lang::Uz => "uz",
            Lang::Ru => "ru",
            Lang::En => "en",
        }
    }

    pub fn parse(s: &str) -> Option<Lang> {
        match s.to_lowercase().as_str() {
            "uz" | "uzb" | "uzbek" => Some(Lang::Uz),
            "ru" | "rus" | "russian" => Some(Lang::Ru),
            "en" | "eng" | "english" => Some(Lang::En),
            _ => None,
        }
    }
}

/// How Uzbek is written.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Script {
    /// sh ch o' g'
    Latin,
    /// ş ç ö ğ, as the model writes
    NewLatin,
    Cyrillic,
    /// Uzbek in Latin, Russian words inside it in Cyrillic
    Mixed,
}

impl Script {
    pub fn parse(s: &str) -> Option<Script> {
        match s {
            "latin" => Some(Script::Latin),
            "new-latin" => Some(Script::NewLatin),
            "cyrillic" => Some(Script::Cyrillic),
            "mixed" => Some(Script::Mixed),
            _ => None,
        }
    }

    fn code(self) -> &'static str {
        match self {
            Script::Latin | Script::NewLatin => "uz-Latn",
            Script::Cyrillic => "uz-Cyrl",
            Script::Mixed => "uz-Latin-Russian",
        }
    }
}

/// Share of the detector's belief each language got. `uz` takes in the Turkic languages: a short Uzbek phrase is often
/// taken for one of them, and nobody asks this server for Tatar.
#[derive(Clone, Copy, Debug, Default)]
struct Belief {
    uz: f32,
    ru: f32,
    en: f32,
}

/// A language is chosen from this belief on, else the home language. The detector is often lost in a phrase of a few
/// seconds; with more speech (`LONG` samples) even a weak lead is right.
const CHOOSE: f32 = 0.35;
const CHOOSE_LONG: f32 = 0.2;
const LONG: usize = 4 * RATE;
/// A passage inside a longer recording leaves the recording's language only from this belief on.
const SWITCH: f32 = 0.7;

impl Belief {
    fn choose(self, speech: usize, home: Lang) -> Lang {
        let all = [(self.uz, Lang::Uz), (self.ru, Lang::Ru), (self.en, Lang::En)];
        let best = all.into_iter().max_by(|a, b| a.0.total_cmp(&b.0)).unwrap();
        if best.0 >= if speech < LONG { CHOOSE } else { CHOOSE_LONG } { best.1 } else { home }
    }

    fn sure(self) -> Option<Lang> {
        [(self.uz, Lang::Uz), (self.ru, Lang::Ru), (self.en, Lang::En)].into_iter().find(|b| b.0 >= SWITCH).map(|b| b.1)
    }
}

pub struct Heard {
    pub words: Vec<Word>,
    /// The language most of the recording is in; none when nobody speaks.
    pub lang: Option<Lang>,
    /// Every stretch and its language, in order; one when the speaker keeps to one language.
    pub parts: Vec<(f32, f32, Lang)>,
}

pub struct Engine {
    uz: Models,
    ru_en: Models,
    ear: lid::Model,
    home: Lang,
}

type Range = (usize, usize);

/// Stretches of speech gathered into passages: cut at a pause of 0.5 s once a passage holds 4 s of speech.
fn passages(ranges: &[Range]) -> Vec<Vec<Range>> {
    let mut out: Vec<Vec<Range>> = Vec::new();
    for &r in ranges {
        match out.last_mut() {
            Some(p) if p.iter().map(|x| x.1 - x.0).sum::<usize>() < 4 * RATE || r.0 - p.last().unwrap().1 < RATE / 2 => p.push(r),
            _ => out.push(vec![r]),
        }
    }
    out
}

/// The speech alone, at most `most` samples of it.
fn gather(pcm: &[f32], ranges: &[Range], most: usize) -> Vec<f32> {
    let mut out: Vec<f32> = Vec::new();
    for &(a, b) in ranges {
        out.extend_from_slice(&pcm[a..b.min(a + most - out.len())]);
        if out.len() >= most {
            break;
        }
    }
    out
}

impl Engine {
    pub fn load(dir: &Path, threads: usize, home: Lang) -> Result<Engine, String> {
        let vad = dir.join("silero_vad.onnx");
        let model = |name: &str| -> Result<Models, String> {
            let mut m = Models::load_file(dir.join(name), &vad).map_err(|e| format!("{name}: {e}"))?;
            m.set_threads(threads);
            Ok(m)
        };
        let mut ear = lid::Model::from_file(dir.join("tinylid.bin")).map_err(|e| format!("tinylid.bin: {e}"))?;
        ear.set_vad(&std::fs::read(&vad).map_err(|e| format!("silero_vad.onnx: {e}"))?)?;
        ear.set_threads(threads);
        Ok(Engine { uz: model("uz.tzf")?, ru_en: model("en-ru-uk.tzf")?, ear, home })
    }

    fn belief(&self, speech: &[f32]) -> Belief {
        let p = self.ear.predict_parallel(speech, lid::Mode::Fast);
        let mut b = Belief::default();
        for (code, p) in self.ear.languages().iter().zip(p) {
            match code.as_str() {
                "uz" | "kk" | "ky" | "tt" | "ba" | "az" | "tk" | "tr" | "tg" | "ug" => b.uz += p,
                "ru" | "uk" | "be" => b.ru += p,
                "en" => b.en += p,
                _ => {}
            }
        }
        b
    }

    /// The language of each stretch of the recording; none when nobody speaks.
    fn parts(&self, pcm: &[f32], fixed: Option<Lang>) -> Vec<(usize, usize, Lang)> {
        let ranges = self.ear.speech_ranges(pcm).unwrap_or_default();
        if ranges.is_empty() {
            return vec![];
        }
        if let Some(l) = fixed {
            return vec![(0, pcm.len(), l)];
        }
        let speech = gather(pcm, &ranges, 30 * RATE);
        let main = self.belief(&speech).choose(speech.len(), self.home);
        let passages = passages(&ranges);
        let mut out: Vec<(usize, usize, Lang)> = vec![];
        for p in &passages {
            let speech = gather(pcm, p, 10 * RATE);
            // one passage is the whole recording; a short one is too little to overrule the rest
            let own = if passages.len() == 1 || speech.len() < 2 * RATE { None } else { self.belief(&speech).sure() };
            let lang = own.unwrap_or(main);
            let (a, b) = (p[0].0, p.last().unwrap().1);
            match out.last_mut() {
                Some(last) if last.2 == lang => last.1 = b,
                Some(last) => {
                    let cut = (last.1 + a) / 2; // in the middle of the pause
                    last.1 = cut;
                    out.push((cut, b, lang));
                }
                None => out.push((0, b, lang)),
            }
        }
        out.last_mut().unwrap().1 = pcm.len();
        out
    }

    fn model(&self, lang: Lang, script: Script) -> (&Models, &'static str) {
        match lang {
            Lang::Uz => (&self.uz, script.code()),
            l => (&self.ru_en, l.code()),
        }
    }

    /// `hint`: words to expect (names, goods); "" for none. `go_on` is asked after every sentence; false stops the work
    /// (the caller went away).
    pub fn hear(&self, pcm: &[f32], lang: Option<Lang>, script: Script, beam: usize, hint: &str, go_on: impl Fn() -> bool) -> Heard {
        let parts = self.parts(pcm, lang);
        let mut words = Vec::new();
        for &(a, b, l) in &parts {
            let (model, code) = self.model(l, script);
            let mut t = Transcription::new(model, &[code], beam);
            if !hint.is_empty() {
                t.set_context(&[(hint, 1.0)], 0.0);
            }
            t.push(&pcm[a..b]);
            t.finish();
            while go_on() {
                let Some(piece) = t.next() else { break };
                words.extend(piece.into_iter().map(|w| word(w, a as f32 / RATE as f32, l, script)));
            }
        }
        let share = |l: Lang| parts.iter().filter(|p| p.2 == l).map(|p| p.1 - p.0).sum::<usize>();
        let lang = parts.iter().map(|p| p.2).max_by_key(|&l| share(l));
        Heard { words, lang, parts: parts.iter().map(|p| (p.0 as f32 / RATE as f32, p.1 as f32 / RATE as f32, p.2)).collect() }
    }

    pub fn live(&self, lang: Option<Lang>, script: Script, beam: usize) -> Live<'_> {
        Live { engine: self, script, beam, session: lang.map(|l| (l, self.session(l, script, beam))), waiting: vec![], checked: 0 }
    }

    fn session(&self, lang: Lang, script: Script, beam: usize) -> Session<'_> {
        let (model, code) = self.model(lang, script);
        let start = std::time::Instant::now();
        let clock: Box<dyn Fn() -> f64> = Box::new(move || start.elapsed().as_secs_f64());
        Session::new(model, &[code], Options { start_lang: code.into(), clock: Some(clock), beam, ..Default::default() })
    }
}

fn word(w: tinyasr::Word, shift: f32, lang: Lang, script: Script) -> Word {
    let latin = lang == Lang::Uz && matches!(script, Script::Latin | Script::Mixed);
    let round = |t: f32| ((t + shift) as f64 * 100.0).round() as f32 / 100.0;
    Word { word: if latin { common_latin(&w.text) } else { w.text }, start: round(w.start), end: round(w.end), join: w.join }
}

pub enum Said {
    Language(Lang),
    /// Final words.
    Final(Vec<Word>),
    /// Words that may still change; replaces the previous one.
    Partial(Vec<Word>),
}

/// Text while someone speaks. With no language given, the first 2 s of speech decide it.
pub struct Live<'m> {
    engine: &'m Engine,
    script: Script,
    beam: usize,
    session: Option<(Lang, Session<'m>)>,
    waiting: Vec<f32>,
    checked: usize,
}

impl Live<'_> {
    /// Whether the language is known now. `last`: no more sound will come.
    fn settle(&mut self, last: bool) -> bool {
        if !last && self.waiting.len() < self.checked + RATE / 2 {
            return false;
        }
        self.checked = self.waiting.len();
        let ranges = self.engine.ear.speech_ranges(&self.waiting).unwrap_or_default();
        let speech = gather(&self.waiting, &ranges, 10 * RATE);
        if speech.is_empty() || (speech.len() < 2 * RATE && !last) {
            if speech.is_empty() && self.waiting.len() > 10 * RATE {
                // a long silence before the first word
                self.waiting.drain(..5 * RATE);
                self.checked = self.waiting.len();
            }
            return false;
        }
        let lang = self.engine.belief(&speech).choose(speech.len(), self.engine.home);
        self.session = Some((lang, self.engine.session(lang, self.script, self.beam)));
        true
    }

    fn run(&mut self, pcm: &[f32], last: bool) -> Vec<Said> {
        let fresh = self.session.is_none();
        if fresh {
            self.waiting.extend_from_slice(pcm);
            if !self.settle(last) {
                return vec![];
            }
        }
        let waiting = std::mem::take(&mut self.waiting);
        let (lang, session) = self.session.as_mut().unwrap();
        let mut events = session.push(if fresh { &waiting } else { pcm });
        if last {
            events.extend(session.finish());
        }
        let say = |ws: Vec<tinyasr::Word>| ws.into_iter().map(|w| word(w, 0.0, *lang, self.script)).collect::<Vec<_>>();
        let first = fresh.then_some(Said::Language(*lang));
        let rest = events.into_iter().filter_map(|e| match e {
            tinyasr::Event::Commit(ws) => Some(Said::Final(say(ws))),
            tinyasr::Event::Partial { open, tail } => Some(Said::Partial(say(open.into_iter().chain(tail).collect()))),
            _ => None,
        });
        first.into_iter().chain(rest).collect()
    }

    pub fn push(&mut self, pcm: &[f32]) -> Vec<Said> {
        self.run(pcm, false)
    }

    pub fn finish(&mut self) -> Vec<Said> {
        self.run(&[], true)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_weak_belief_keeps_the_home_language() {
        let weak = Belief { uz: 0.05, ru: 0.22, en: 0.1 };
        assert_eq!(weak.choose(2 * RATE, Lang::Uz), Lang::Uz);
        assert_eq!(weak.choose(2 * RATE, Lang::En), Lang::En);
        assert_eq!(weak.choose(8 * RATE, Lang::Uz), Lang::Ru);
        assert_eq!(Belief { uz: 0.3, ru: 0.6, en: 0.0 }.choose(2 * RATE, Lang::Uz), Lang::Ru);
        assert_eq!(Belief { uz: 0.6, ru: 0.38, en: 0.0 }.choose(2 * RATE, Lang::Ru), Lang::Uz);
        assert_eq!(Belief { uz: 0.1, ru: 0.6, en: 0.2 }.sure(), None);
    }

    #[test]
    fn passages_are_cut_only_at_pauses() {
        let s = RATE;
        assert_eq!(passages(&[(0, 5 * s), (5 * s + s / 4, 7 * s), (8 * s, 9 * s)]).len(), 2);
        assert_eq!(passages(&[(0, s), (3 * s, 4 * s), (6 * s, 7 * s)]).len(), 1);
        assert!(passages(&[]).is_empty());
    }

    #[test]
    fn gather_stops_at_the_limit() {
        let x = vec![0.0; 100];
        assert_eq!(gather(&x, &[(0, 40), (50, 100)], 60).len(), 60);
        assert_eq!(gather(&x, &[(0, 40)], 60).len(), 40);
    }
}
