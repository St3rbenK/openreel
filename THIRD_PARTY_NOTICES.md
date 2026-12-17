# Third-party notices

OpenReel é licenciado sob a licença MIT (veja `LICENSE`). Partes deste projeto foram
adaptadas ou inspiradas em projetos open source de terceiros, listados abaixo.

## OpenCut

- Projeto: https://github.com/opencut-app/opencut
- Licença: MIT
- Uso no OpenReel: referência de produto/design (tema neutro escuro, abas
  Mídia/Texto/Legendas, presets de texto), parser/gerador SubRip adaptado de
  `crates/editor/src/captions.rs`, conceitos de snap magnético, opções de
  exportação/estimativa de tamanho, formato de projeto com caminhos relativos,
  recuperação de autosave e geração de waveform (50 picos/s).

```
Copyright 2026 OpenCut

Permission is hereby granted, free of charge, to any person obtaining a copy
of this software and associated documentation files (the “Software”), to deal
in the Software without restriction, including without limitation the rights
to use, copy, modify, merge, publish, distribute, sublicense, and/or sell
copies of the Software, and to permit persons to whom the Software is
furnished to do so, subject to the following conditions:

The above copyright notice and this permission notice shall be included in all
copies or substantial portions of the Software.

THE SOFTWARE IS PROVIDED “AS IS”, WITHOUT WARRANTY OF ANY KIND, EXPRESS OR
IMPLIED, INCLUDING BUT NOT LIMITED TO THE WARRANTIES OF MERCHANTABILITY,
FITNESS FOR A PARTICULAR PURPOSE AND NONINFRINGEMENT. IN NO EVENT SHALL THE
AUTHORS OR COPYRIGHT HOLDERS BE LIABLE FOR ANY CLAIM, DAMAGES OR OTHER
LIABILITY, WHETHER IN AN ACTION OF CONTRACT, TORT OR OTHERWISE, ARISING FROM,
OUT OF OR IN CONNECTION WITH THE SOFTWARE OR THE USE OR OTHER DEALINGS IN THE
SOFTWARE.
```

## whisper.cpp / whisper-rs

As legendas automáticas usam `whisper-rs`/`whisper.cpp` (MIT) e modelos
multilíngues do projeto `ggerganov/whisper.cpp` hospedados no Hugging Face,
baixados localmente na primeira utilização.

## Crates Rust

As dependências Rust utilizadas (eframe/egui, rfd, ab_glyph, image, ureq,
serde, serde_json) mantêm suas próprias licenças; consulte `Cargo.lock` e os
respectivos repositórios para detalhes.

## FFmpeg

No macOS e Linux, o OpenReel utiliza o executável do FFmpeg instalado no
sistema ou configurado por `FFMPEG_PATH`/`FFPROBE_PATH`. No Windows, o
instalador MSI e o ZIP portátil incluem uma build estática do FFmpeg
(build shared GPL do BtbN FFmpeg Builds, com `ffmpeg.exe`, `ffprobe.exe`, `ffplay.exe`, DLLs e o arquivo de licença correspondente). O FFmpeg é um projeto separado sujeito
às suas próprias licenças (LGPL/GPL dependendo da build).
