//! Writing: the Uzbek alphabets, sentences, subtitles.

use serde::Serialize;

#[derive(Serialize, Clone, Debug, PartialEq)]
pub struct Word {
    pub word: String,
    pub start: f32,
    pub end: f32,
    /// Written onto the previous word with no space.
    #[serde(skip)]
    pub join: bool,
}

#[derive(Serialize, Clone, Debug)]
pub struct Segment {
    pub id: usize,
    pub start: f32,
    pub end: f32,
    pub text: String,
}

/// The Uzbek model writes one letter per sound (ş ç ö ğ). Most people write sh ch o' g': spell them so.
pub fn common_latin(word: &str) -> String {
    let chars: Vec<char> = word.chars().collect();
    let mut out = String::with_capacity(word.len() + 4);
    for (i, &c) in chars.iter().enumerate() {
        // "ŞAHAR" gives "SHAHAR", "Şahar" gives "Shahar"
        let caps = chars.get(i + 1).or(i.checked_sub(1).and_then(|p| chars.get(p))).is_some_and(|n| n.is_uppercase());
        match c {
            'ş' => out.push_str("sh"),
            'ç' => out.push_str("ch"),
            'ö' => out.push_str("o'"),
            'ğ' => out.push_str("g'"),
            'Ş' => out.push_str(if caps { "SH" } else { "Sh" }),
            'Ç' => out.push_str(if caps { "CH" } else { "Ch" }),
            'Ö' => out.push_str("O'"),
            'Ğ' => out.push_str("G'"),
            'ʼ' | '’' | 'ʻ' => out.push('\''),
            c => out.push(c),
        }
    }
    out
}

pub fn join(words: &[Word]) -> String {
    let mut text = String::new();
    for w in words {
        if !w.join && !text.is_empty() {
            text.push(' ');
        }
        text.push_str(&w.word);
    }
    text
}

const PAUSE: f32 = 1.2;
const LINE: usize = 84; // two subtitle lines

/// Words into sentences: a new one after . ? ! …, after a pause, or when it gets too long for a subtitle.
pub fn segments(words: &[Word]) -> Vec<Segment> {
    let mut out: Vec<Segment> = Vec::new();
    let mut from = 0;
    for i in 0..words.len() {
        let ends = words[i].word.trim_end_matches(['"', '\'', '»', ')']).ends_with(['.', '?', '!', '…']);
        let next = words.get(i + 1);
        let long = || join(&words[from..=i]).chars().count() + next.map_or(0, |n| n.word.chars().count() + 1) > LINE;
        if next.is_none_or(|n| !n.join && (ends || n.start - words[i].end > PAUSE || long())) {
            out.push(Segment { id: out.len(), start: words[from].start, end: words[i].end, text: join(&words[from..=i]) });
            from = i + 1;
        }
    }
    out
}

fn clock(t: f32, comma: char) -> String {
    let ms = (t.max(0.0) as f64 * 1000.0).round() as u64;
    format!("{:02}:{:02}:{:02}{comma}{:03}", ms / 3_600_000, ms / 60_000 % 60, ms / 1000 % 60, ms % 1000)
}

pub fn srt(s: &[Segment]) -> String {
    s.iter().map(|x| format!("{}\n{} --> {}\n{}\n\n", x.id + 1, clock(x.start, ','), clock(x.end, ','), x.text)).collect()
}

pub fn vtt(s: &[Segment]) -> String {
    let cues: String = s.iter().map(|x| format!("{} --> {}\n{}\n\n", clock(x.start, '.'), clock(x.end, '.'), x.text)).collect();
    format!("WEBVTT\n\n{cues}")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn w(word: &str, start: f32, end: f32) -> Word {
        Word { word: word.into(), start, end, join: false }
    }

    #[test]
    fn latin() {
        assert_eq!(common_latin("Şahar"), "Shahar");
        assert_eq!(common_latin("ŞAHAR"), "SHAHAR");
        assert_eq!(common_latin("TOŞ"), "TOSH");
        assert_eq!(common_latin("çöp"), "cho'p");
        assert_eq!(common_latin("oğir"), "og'ir");
        assert_eq!(common_latin("дом"), "дом");
    }

    #[test]
    fn sentences_and_pauses() {
        let s = segments(&[w("Salom.", 0.0, 0.5), w("Narxi", 0.6, 1.0), w("qancha?", 1.0, 1.4), w("bor", 1.5, 1.8), w("yoq", 4.0, 4.4)]);
        assert_eq!(s.iter().map(|x| x.text.as_str()).collect::<Vec<_>>(), ["Salom.", "Narxi qancha?", "bor", "yoq"]);
        assert!(segments(&[]).is_empty());
    }

    #[test]
    fn long_talk_is_cut() {
        let words: Vec<Word> = (0..60).map(|i| w("speaking", i as f32 * 0.4, i as f32 * 0.4 + 0.4)).collect();
        let s = segments(&words);
        assert!(s.len() > 5 && s.iter().all(|x| x.text.chars().count() <= LINE));
        assert_eq!(s.iter().map(|x| x.text.split(' ').count()).sum::<usize>(), 60);
    }

    #[test]
    fn subtitles() {
        let s = segments(&[w("Salom.", 3661.5, 3662.0)]);
        assert_eq!(srt(&s), "1\n01:01:01,500 --> 01:01:02,000\nSalom.\n\n");
        assert_eq!(vtt(&s), "WEBVTT\n\n01:01:01.500 --> 01:01:02.000\nSalom.\n\n");
    }
}
