# Whose work this is

ovoz-matn is free software under the GNU General Public License, version 3 or later ([LICENSE](LICENSE)).

| Part | By | Licence |
|---|---|---|
| Speech recognition, language detection and their models ([tinyasr](https://github.com/dkaraush/tinyasr), copied into `vendor/tinyasr`, version in `UPSTREAM_COMMIT`; models downloaded by `scripts/models.sh`) | dkaraush; the Uzbek model together with [kotib.ai](https://kotib.ai/) | GPL-3.0-or-later |
| The shape of the server and of live text ([uz-stt](https://github.com/mfs1011/uz-stt), [fork](https://github.com/udev-21/uz-stt)) | Ma'ruf Sheraliyev, udev-21 | GPL-3.0-or-later |
| Speech or silence ([Silero VAD](https://github.com/snakers4/silero-vad)) | Silero Team | MIT |
| Recordings in `samples/` (cut, joined and compressed) from [FLEURS](https://huggingface.co/datasets/google/fleurs) | Google | CC BY 4.0 |
| Reading sound files: [ffmpeg](https://ffmpeg.org), a separate program | FFmpeg developers | LGPL/GPL |

The Rust libraries are listed in `Cargo.lock`; all of them are under permissive licences.
