# OpenReel

[![Release](https://github.com/St3rbenK/openreel/actions/workflows/release.yml/badge.svg)](https://github.com/St3rbenK/openreel/actions/workflows/release.yml)
[![License: MIT](https://img.shields.io/badge/license-MIT-green.svg)](./LICENSE)

Editor de vídeo desktop **open source (MIT)**, local e gratuito, escrito **100% em Rust puro** com interface nativa em `egui`/`eframe` e renderização real via **FFmpeg**. Inspirado no fluxo linear do CapCut e no excelente trabalho do [OpenCut](https://github.com/opencut-app/opencut) (também MIT) como referência de produto, design e recursos.

> Seus arquivos nunca saem do seu computador. Sem upload, sem conta, sem marca d'água, sem Electron/WebView.

## Downloads

Baixe o instalador do seu sistema na página de [Releases](https://github.com/St3rbenK/openreel/releases):

- **macOS (Intel + Apple Silicon):** `OpenReel-macos-universal.dmg` — arraste o OpenReel para Aplicativos.
- **Windows:** `OpenReel-windows-x86_64.msi` (instalador) ou `OpenReel-windows-x86_64-portable.zip`.
- **Linux (Debian/Ubuntu):** `openreel_<versão>_amd64.deb` — `sudo apt install ./openreel_*.deb`
- **Linux (Fedora/RHEL/openSUSE):** `openreel-<versão>-1.<arch>.rpm` — `sudo dnf install ./openreel-*.rpm`
- **Linux portátil:** `OpenReel-linux-x86_64.tar.gz`

O app também verifica automaticamente o **GitHub Releases** ao abrir: quando há uma versão nova, aparece um botão verde **“⬆ Atualização vX.Y.Z”** na barra superior com as notas da release, download do instalador recomendado para o seu sistema (DMG/MSI/DEB/RPM), barra de progresso e botão para abrir o instalador baixado. O chip `vX.Y.Z` abre o mesmo painel para verificar manualmente.

> **Assinatura:** o app macOS é assinado em modo ad-hoc (roda em Intel e Apple Silicon). Se o Gatekeeper avisar que o app foi baixado da internet, clique com o botão direito em OpenReel → **Abrir** (ou `xattr -dr com.apple.quarantine /Applications/OpenReel.app`). O instalador do Windows não é assinado com certificado comercial; se o SmartScreen aparecer, clique em **Mais informações → Executar assim mesmo**.

### Requisitos de runtime

- **FFmpeg / FFprobe** no `PATH` (ou `FFMPEG_PATH` / `FFPROBE_PATH`). No macOS: `brew install ffmpeg`; no Ubuntu/Debian: `sudo apt install ffmpeg`; no Fedora: `sudo dnf install ffmpeg`.
- `ffplay` é opcional (usado para monitorar áudio durante o playback).
- No Linux, o app usa o `xdg-desktop-portal` para os diálogos nativos de arquivo (padrão em desktops modernos).
- Se o FFmpeg não for encontrado, o OpenReel mostra um aviso **“⚠ FFmpeg ausente”** na barra superior com instruções de instalação e opção de abrir ffmpeg.org.

## Recursos

### Fluxo linear de edição (importar → editar → exportar)
- **Barra superior** com projeto, Novo/Abrir/Recentes/Salvar, indicador de alterações não salvas, chip de versão/atualização e Exportar.
- **Painel esquerdo com abas** no estilo CapCut/OpenCut:
  - **Mídia** — importe arrastando arquivos para a janela ou pelo botão; adicione na trilha principal, overlay ou áudio em um clique.
  - **Texto** — presets *Texto*, *Título* e *Etiqueta* (como no OpenCut), adicionados no playhead.
  - **Legendas** — criar legenda, **importar/exportar SRT**, lista clicável com timestamps.
- **Preview em tempo real** com vídeo, overlays com transparência, textos e legendas estilizados.
  - **Arraste textos e legendas diretamente no preview** para posicionar.
  - Seleção do texto ativo com contorno; clique no preview dá play/pause.
- **Timeline com 5 trilhas**: Vídeo, Overlay, Texto, Legendas e Áudio.
  - Arrastar clipes, cortar pelas bordas (trim), dividir no playhead (`S`, `C` ou `⌘/Ctrl+B`), remover (`Del`).
  - **Ímã / Snap** nas bordas de clipes, playhead e início, com linha-guia amarela.
  - **Ripple delete** opcional: ao remover, fecha o espaço e puxa os clipes seguintes.
  - **Multi-seleção** (`Shift+clique`), **copiar/colar/duplicar** (`⌘/Ctrl+C/V/D`), **menu de contexto** com botão direito (dividir, duplicar, copiar, colar, remover), `⌘/Ctrl+A` seleciona tudo.
  - **Miniaturas** de vídeos/imagens dentro dos clipes, **waveforms** de áudio geradas via FFmpeg (50 picos/s, como no OpenCut) e badge de velocidade.
  - Zoom com slider, botão **Ajustar** e tecla `Z`.
- **Inspetor contextual**:
  - Vídeo/áudio: tempo, **velocidade** (0.25×–4× com presets, mantendo o tom do áudio), volume 0–200%, **fade in/out de áudio**, **fade de vídeo** (transição por fade para preto).
  - **Cor e filtros** para vídeo/overlay: presets *Original*, *P&B*, *Vívido*, *Quente*, *Frio*, *Cinema* + sliders de brilho, contraste, saturação e temperatura — os mesmos filtros FFmpeg (`eq`/`colorbalance`) são aplicados no preview e na exportação.
  - **Enquadramento**: *Caber* (contain) ou *Preencher* (cover/crop).
  - **Transformar overlay**: escala, posição X/Y, rotação e opacidade — refletidos no preview e no MP4.
  - Textos/legendas: conteúdo, tamanho, **negrito**, **fundo**, paleta de 8 cores + seletor, posição (Topo/Meio/Base para legendas; X/Y para textos livres).
  - Projeto: formatos 16:9 1080p/720p, 9:16 vertical, 1:1 quadrado, resolução customizada e FPS.
- **Reprodução**: play/pause (`Espaço`), loop (`↻ Repetir`), `J/K/L`, avanço quadro a quadro (`,`/`.`), áudio de múltiplos clipes misturado via `ffplay`, playhead com auto-scroll.
- **Desfazer / Refazer** com histórico de até 80 snapshots, agrupando edições seguidas no inspetor; arrastos contam como um único passo.
- **Projetos salvos em JSON** (`.openreel.json`) com escrita atômica e caminhos relativos para religar mídias se a pasta for movida (como no OpenCut).
- **Autosave e recuperação** de sessão após fechamento inesperado, **projetos recentes**, confirmação ao fechar/abrir/novo com alterações não salvas.
- **Drag & drop** de mídias do Finder/Explorer/Nautilus direto para a janela.

### Exportação
- Diálogo com **Formato** (`MP4 vídeo`, `MP3 áudio`, `GIF animado`), **presets de redes sociais** (YouTube 16:9, TikTok/Reels 9:16, Instagram 1:1, 60 fps), **Resolução** (Original/720p/1080p/2K/4K), **FPS** (Original/24/25/30/50/60), **Qualidade** (Arquivo menor / Recomendado / Maior qualidade) e estimativa de tamanho.
- **Aceleração por hardware** quando o FFmpeg local oferece `h264_videotoolbox` (macOS), `h264_nvenc`, `h264_qsv` ou `h264_amf`.
- Renderização em background com **barra de progresso real** e botão **Cancelar exportação**.
- Composição via `filter_complex`: `scale`/`pad`/`crop`, overlays com `tpad`/`overlay`/`rotate`/`colorchannelmixer`, mixagem de áudio com `adelay`/`amix`, `atempo` para velocidade, `afade`, H.264 (`libx264`) + AAC 192 kbps, `+faststart`.
- **Textos e legendas não dependem do filtro `drawtext` do FFmpeg**: são rasterizados em Rust (via `ab_glyph`) para PNGs transparentes e compostos como camadas. Funciona mesmo em builds do FFmpeg sem FreeType.

## Rodando a partir do código

Requisitos: [Rust](https://www.rust-lang.org/tools/install) stable e [FFmpeg](https://ffmpeg.org/) no `PATH`.

```bash
cargo run --release
```

### Testes

```bash
cargo test
```

Os testes cobrem parser/gerador SRT, posições de legenda, estimativa de exportação, `atempo`, exportação completa (MP4 com velocidade + overlay transformado + ajustes de cor + legenda + texto, MP3 e GIF) validada via `ffprobe`, probe/extração de quadros/waveform, round-trip de arquivo de projeto e comparação de versões/asset de atualização. Testes que dependem de FFmpeg são pulados automaticamente se ele não estiver instalado.

### Empacotamento

- **macOS:** `packaging/macos/build_macos.sh [binário]` gera `.app` + `.dmg` (suporta binário universal via `lipo`; `DMG_ARCH=universal` controla o nome do arquivo).
- **Linux:** `packaging/linux/build_deb.sh` gera `.deb` e `packaging/linux/build_rpm.sh` gera `.rpm` com rpmbuild.
- **Windows:** `packaging/windows/openreel.wxs` gera o `.msi` com WiX v3 (candle/light).
- **GitHub Actions:** `.github/workflows/release.yml` roda em tags `v*`, compila macOS universal, Linux e Windows, empacota DMG/MSI/ZIP/DEB/RPM/TAR.GZ e publica automaticamente no GitHub Releases.

## Atalhos de teclado

| Tecla | Ação |
| --- | --- |
| `Espaço` | Reproduzir / pausar |
| `J` / `K` / `L` | Voltar 1s / pausar / reproduzir |
| `,` / `.` | Quadro anterior / próximo |
| `S`, `C` ou `⌘/Ctrl+B` | Dividir clipe selecionado no playhead |
| `Delete` / `Backspace` | Remover clipes selecionados |
| `⌘/Ctrl+C` / `⌘/Ctrl+V` / `⌘/Ctrl+D` | Copiar / colar no playhead / duplicar |
| `⌘/Ctrl+A` | Selecionar todos os clipes |
| `Shift+clique` | Adicionar/remover clipe da seleção |
| `Z` | Ajustar zoom à timeline |
| `Esc` | Fechar menu / limpar seleção |
| `⌘/Ctrl+Z` | Desfazer |
| `⇧⌘/Ctrl+Z` ou `Ctrl+Y` | Refazer |
| `⌘/Ctrl+N` / `⌘/Ctrl+O` / `⌘/Ctrl+S` / `⇧⌘/Ctrl+S` | Novo / abrir / salvar / salvar como |

## Arquitetura

```
src/
  main.rs          Ponto de entrada eframe/egui + ícone da janela
  app.rs           Interface, timeline, preview, playhead, atalhos, modais, updater UI
  model.rs         Project, Clip, MediaAsset, trilhas, helpers de tempo
  effects.rs       Filtros de cor e fades compartilhados entre preview e export
  media.rs         ffprobe, miniaturas, waveform, preview em streaming via FFmpeg
  export.rs        ExportOptions, MP4/MP3/GIF, hardware accel, progresso e cancelamento
  text_render.rs   Rasterização de textos/legendas em PNG transparente (ab_glyph)
  captions.rs      SRT parse/write, posições e paleta de cores
  project_io.rs    Salvar/abrir .openreel.json com escrita atômica e relink
  app_paths.rs     Pasta de configuração, autosave e projetos recentes
  update.rs        Checagem de releases no GitHub, comparação de versão e download
packaging/         Ícones (PNG/ICNS/ICO), scripts macOS/Linux/Windows e WXS
.github/workflows/release.yml  Build e publicação multiplataforma
```

## Inspiração e créditos

Este projeto usa o [OpenCut](https://github.com/opencut-app/opencut) (MIT) como base de referência para produto, design e funcionalidades. Foram adaptados/reescritos em egui + Rust:

- Tema neutro escuro (zinc) com um único acento índigo e abas Mídia/Texto/Legendas.
- Presets de texto (Texto/Título/Etiqueta) e estilos de legenda com posição Topo/Meio/Base e paleta de 8 cores.
- Parser/gerador SubRip (`captions.rs`), snap magnético com linha-guia, opções de exportação (resolução/FPS/qualidade + estimativa de tamanho), aceleração por hardware, formato de arquivo de projeto atômico com caminhos relativos, autosave/recovery, atalhos e geração de waveform com 50 picos/s.

Código original deste repositório: Rust puro com UI `egui`, pipeline de preview por processo FFmpeg, rasterização de texto própria, updater GitHub Releases e empacotamento multiplataforma. Licença MIT — veja [LICENSE](./LICENSE).

## Limitações conhecidas / próximos passos

- Legendas automáticas (Whisper) ainda não incluídas; há importação/exportação SRT e edição manual.
- Transições implementadas são fades de entrada/saída; transições criativas entre clipes (wipe/zoom/glitch/xfade), keyframes, máscaras/chroma key e templates de efeitos ainda não.
- Preview de áudio usa múltiplos processos `ffplay` e não aplica fades/velocidade/efeitos de voz com precisão (a exportação aplica).
- Uma trilha por tipo (Vídeo, Overlay, Texto, Legendas, Áudio); múltiplas lanes de overlay/áudio e ducking automático ainda não.
- Sem biblioteca de músicas/figurinhas, compressão/pacotes de assets em nuvem ou recursos de IA generativa.
- Sem integração com armazenamento em nuvem/colaboração; projetos ficam locais no computador.

OpenReel é um projeto independente e não é afiliado ao CapCut/ByteDance nem ao OpenCut.
