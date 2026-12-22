//! Any sound or video file into 16 kHz mono, through ffmpeg.

use std::process::Stdio;
use std::time::Duration;

use tokio::io::AsyncReadExt;

use crate::engine::RATE;

#[derive(Debug, PartialEq)]
pub enum Bad {
    NotSound,
    TooLong,
    Server(String),
}

/// Containers ffmpeg may open. Playlists and the like are left out: they make ffmpeg read other files or addresses.
const FORMATS: &str = "ogg,matroska,webm,mov,mp4,m4a,3gp,3g2,mj2,mp3,wav,aac,flac,amr,aiff,caf,asf,avi,mpegts,w64";

pub async fn decode(sound: &[u8], longest: usize) -> Result<Vec<f32>, Bad> {
    let server = |e: std::io::Error| Bad::Server(e.to_string());
    // a file, not a pipe: an m4a may keep its table of contents at the end
    let file = tempfile::NamedTempFile::new().map_err(server)?;
    tokio::fs::write(file.path(), sound).await.map_err(server)?;
    let mut ffmpeg = tokio::process::Command::new("ffmpeg")
        .args(["-nostdin", "-v", "error", "-threads", "2", "-protocol_whitelist", "file,pipe", "-format_whitelist", FORMATS, "-i"])
        .arg(file.path())
        .args(["-map", "0:a:0", "-t", &(longest + 1).to_string(), "-ac", "1", "-ar", "16000", "-f", "s16le", "pipe:1"])
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .kill_on_drop(true)
        .spawn()
        .map_err(|e| Bad::Server(format!("ffmpeg does not start: {e}")))?;
    let mut raw = Vec::new();
    let mut pipe = ffmpeg.stdout.take().unwrap();
    // a broken file may still give its sound up to the break, so only what came out counts, not the exit code
    match tokio::time::timeout(Duration::from_secs(60), pipe.read_to_end(&mut raw)).await {
        Ok(Ok(_)) => {}
        Ok(Err(e)) => return Err(server(e)),
        Err(_) => return Err(Bad::NotSound),
    }
    let _ = ffmpeg.wait().await;
    let pcm: Vec<f32> = raw.chunks_exact(2).map(|b| i16::from_le_bytes([b[0], b[1]]) as f32 / 32768.0).collect();
    if pcm.len() < RATE / 10 {
        return Err(Bad::NotSound);
    }
    if pcm.len() > longest * RATE + RATE / 10 {
        return Err(Bad::TooLong);
    }
    Ok(pcm)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn wav(seconds: usize) -> Vec<u8> {
        let n = (seconds * RATE * 2) as u32;
        let mut b = b"RIFF".to_vec();
        b.extend((36 + n).to_le_bytes());
        b.extend(b"WAVEfmt \x10\0\0\0\x01\0\x01\0");
        b.extend((RATE as u32).to_le_bytes());
        b.extend((RATE as u32 * 2).to_le_bytes());
        b.extend(b"\x02\0\x10\0data");
        b.extend(n.to_le_bytes());
        b.extend(vec![0; n as usize]);
        b
    }

    #[tokio::test]
    async fn sound_and_not_sound() {
        assert_eq!(decode(&wav(2), 10).await.unwrap().len(), 2 * RATE);
        assert_eq!(decode(&wav(4), 2).await, Err(Bad::TooLong));
        assert_eq!(decode(b"hello, this is no sound at all", 10).await, Err(Bad::NotSound));
        assert_eq!(decode(b"", 10).await, Err(Bad::NotSound));
    }

    #[tokio::test]
    async fn a_playlist_reads_nothing() {
        let real = tempfile::Builder::new().suffix(".wav").tempfile().unwrap();
        std::fs::write(real.path(), wav(2)).unwrap();
        let list = format!("#EXTM3U\n#EXT-X-TARGETDURATION:2\n#EXTINF:2,\nfile://{}\n#EXT-X-ENDLIST\n", real.path().display());
        assert_eq!(decode(list.as_bytes(), 10).await, Err(Bad::NotSound));
        let concat = format!("ffconcat version 1.0\nfile '{}'\n", real.path().display());
        assert_eq!(decode(concat.as_bytes(), 10).await, Err(Bad::NotSound));
    }
}
