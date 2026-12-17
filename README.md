# OpenReel

[![Release](https://github.com/St3rbenK/openreel/actions/workflows/release.yml/badge.svg)](https://github.com/St3rbenK/openreel/actions/workflows/release.yml)
[![License: MIT](https://img.shields.io/badge/license-MIT-green.svg)](./LICENSE)

Editor de vídeo desktop **open source (MIT)**, local e gratuito, escrito **100% em Rust puro** com interface nativa em `egui`/`eframe` e renderização real via **FFmpeg**. Inspirado no fluxo linear do CapCut e no excelente trabalho do [OpenCut](https://github.com/opencut-app/opencut) (também MIT) como referência de produto, design e recursos.

> Seus arquivos nunca saem do seu computador. Sem upload, sem conta, sem marca d'água, sem Electron/WebView.

## Downloads

Baixe o instalador do seu sistema na página de [Releases](https://github.com/St3rbenK/openreel/releases):

- **macOS (Intel + Apple Silicon):** `OpenReel-macos-universal.dmg` — arraste o OpenReel para Aplicativos.
- **Windows:** `OpenReel-windows-x86_64.msi` (instalador) ou `OpenReel-windows-x86_64-portable.zip` — ambos incluem **FFmpeg, FFprobe e FFplay embutidos** na pasta `ffmpeg` do app, funcionando sem instalar nada extra.
- **Linux (Debian/Ubuntu):** `openreel_<versão>_amd64.deb` — `sudo apt install ./openreel_*.deb`
- **Linux (Fedora/RHEL/openSUSE):** `openreel-<versão>-1.<arch>.rpm` — `sudo dnf install ./openreel-*.rpm`
- **Linux portátil:** `OpenReel-linux-x86_64.tar.gz`

O app também verifica automaticamente o **GitHub Releases** ao abrir: quando há uma versão nova, aparece um botão verde **“⬆ Atualização vX.Y.Z”** na barra superior com as notas da release, download do instalador recomendado para o seu sistema (DMG/MSI/DEB/RPM), barra de progresso e botão para abrir o instalador baixado. O chip `vX.Y.Z` abre o mesmo painel para verificar manualmente.

> **Assinatura:** o app macOS é assinado em modo ad-hoc (roda em Intel e Apple Silicon). Se o Gatekeeper avisar que o app foi baixado da internet, clique com o botão direito em OpenReel → **Abrir** (ou `xattr -dr com.apple.quarantine /Applications/OpenReel.app`). O instalador do Windows não é assinado com certificado comercial; se o SmartScreen aparecer, clique em **Mais informações → Executar assim mesmo**.

### Requisitos de runtime

- **FFmpeg / FFprobe** no `PATH` (ou `FFMPEG_PATH` / `FFPROBE_PATH`). No macOS: `brew install ffmpeg`; no Ubuntu/Debian: `sudo apt install ffmpeg`; no Fedora: `sudo dnf install ffmpeg`. No **Windows**, o instalador MSI e o ZIP portátil já trazem `ffmpeg.exe`, `ffprobe.exe` e `ffplay.exe` na subpasta `ffmpeg` ao lado do executável.
- O app procura os binários em: pasta do executável, subpastas `ffmpeg`/`bin`, pasta de configuração do OpenReel, `PATH`, e caminhos comuns do sistema (no Windows: Program Files, Chocolatey, Scoop, WinGet Packages; no macOS: Homebrew/MacPorts/`~/bin`; no Linux: `/usr/bin`, `/usr/local/bin`, snap, Linuxbrew).
- `ffplay` é opcional (usado para monitorar áudio durante o playback).
- No Linux, o app usa o `xdg-desktop-portal` para os diálogos nativos de arquivo (padrão em desktops modernos).
- Se o FFmpeg não for encontrado, o OpenReel mostra um aviso **“⚠ FFmpeg ausente”** na barra superior com instruções de instalação e opção de abrir ffmpeg.org.

## Recursos

### Design e experiência
- **Novo ícone OpenReel** em squircle com gradiente índigo→azul→ciano e moldura de vídeo com play em recorte: gerado em todos os tamanhos e empacotado como **PNG (16–1024), ICNS (macOS, 10 tamanhos) e ICO (Windows, 16–256)**, além de **8 tamanhos hicolor** em `.deb`/`.rpm`/tar.gz no Linux. No Windows o ícone e os metadados de versão também ficam **embutidos no `openreel.exe`** (winresource); no macOS o `.app` usa o ICNS via `Info.plist`; a janela e a barra superior usam o novo ícone.
- **Interface refinada**: paleta azul-ardósia profunda com acento índigo, cantos arredondados consistentes nos widgets, barra superior redesenhada com logo, botões de arquivo delimitados, chip de versão, aviso de atualização e ajuda; abas segmentadas com estado ativo destacado; área de preview com cartão de boas-vindas, badge arredondado e barra de transporte mais clara; estados vazios com zona de soltar arquivos; **modal Ajuda e Sobre (F1)** com logo, status do FFmpeg, tabela de atalhos, créditos e links GitHub/Releases.
- **Integração desktop**: aceita arquivos e projetos `.openreel.json` passados por linha de comando (`openreel vídeo.mp4` / `openreel projeto.openreel.json`), e o `.desktop` usa `Exec=openreel %F`.

### Fluxo linear de edição (importar → editar → exportar)
- **Barra superior** com projeto, Novo/Abrir/Recentes/Salvar, indicador de alterações não salvas, ajuda `?`, chip de versão/atualização e Exportar.
- **Painel esquerdo com abas** no estilo CapCut/OpenCut:
  - **Mídia** — importe arrastando arquivos para a janela ou pelo botão; adicione na trilha principal, overlay ou áudio em um clique.
  - **Texto** — presets *Texto*, *Título*, *Etiqueta*, *Destaque* e *Neon*, adicionados no playhead.
  - **Legendas** — criar legenda, **importar/exportar SRT**, lista clicável com timestamps e **legendas automáticas com Whisper local** (escolha do modelo Rápido/Melhor/Máximo, seleção de idioma, download do modelo com progresso, transcrição cancelável e checagem SHA-256; o modelo é baixado uma vez para a pasta de configuração do app e o áudio da timeline é extraído via FFmpeg com volume, fades, velocidade e efeitos).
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
  - **Chroma key**: remoção de fundo por cor (verde/azul/custom) com sliders de semelhança e suavidade, aplicada no preview (`colorkey`) e na exportação.
  - **Transições criativas** de entrada/saída por clipe: fade preto, fade branco, deslizar ←/→/↑/↓, zoom in e zoom out, com duração ajustável — preview e exportação usam as mesmas expressões FFmpeg.
  - **Transições cruzadas `xfade` entre clipes adjacentes da trilha principal**: fade, dissolve, fade preto/branco, wipes, slides, círculo abrindo/fechando, radial, pixelize, smooth e desfoque. Ao definir a transição, o próximo clipe e os seguintes são deslocados para criar a sobreposição (a timeline encolhe), com renderização fiel no preview e no MP4.
  - **Máscaras de forma** para overlays: círculo, oval, retângulo arredondado e diamante, aplicadas via máscara alpha `geq` no preview e na exportação.
  - **Transformar overlay + keyframes**: escala, posição X/Y, rotação e opacidade; com keyframes animáveis pelo playhead (botão *＋ Keyframe no playhead*, ajuste dos sliders em tempos diferentes, lista de keyframes removíveis). As expressões `overlay`/`scale`/`rotate`/`geq` do FFmpeg reproduzem a animação no MP4.
  - **Efeitos de voz/áudio** por clipe: *Voz nítida*, *Grave*, *Agudo*, *Rádio*, *Eco* e *Reduzir ruído* (`highpass`/`acompressor`/`equalizer`/`aecho`/`afftdn`), aplicados no preview via `ffplay -af` e na exportação.
  - **Ducking automático**: opção no inspetor do projeto que abaixa os clipes da trilha Áudio para 35% enquanto clipes de Vídeo/Overlay com som estiverem ativos — vale para preview, exportação (MP4/MP3) e transcrição automática.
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

Os testes cobrem parser/gerador SRT, posições de legenda, estimativa de exportação, `atempo`, exportação completa (MP4 com xfade entre clipes + velocidade + overlay com keyframes/transição/chroma key/máscara + ducking + ajustes de cor + efeito de voz + legenda + texto, MP3 e GIF) validada via `ffprobe`, probe/extração de quadros/waveform, round-trip de arquivo de projeto e comparação de versões/asset de atualização. Há também testes ignorados sob demanda para transcrição real com Whisper (`OPENREEL_SPEECH_FIXTURE=... cargo test -- --ignored`) e consulta ao vivo do GitHub Releases. Testes que dependem de FFmpeg são pulados automaticamente se ele não estiver instalado.

### Empacotamento

- **Ícones:** `packaging/make_icons.py` gera `packaging/icons/*.png`, `icon.icns` (via iconutil/sips) e `icon.ico` (multi-resolução) sem dependências externas.
- **macOS:** `packaging/macos/build_macos.sh [binário]` gera `.app` + `.dmg` (suporta binário universal via `lipo`; `DMG_ARCH=universal` controla o nome do arquivo).
- **Linux:** `packaging/linux/build_deb.sh` gera `.deb` e `packaging/linux/build_rpm.sh` gera `.rpm` com rpmbuild, ambos instalando ícones hicolor em 8 tamanhos e `.desktop` com `Exec=openreel %F`.
- **Windows:** `build.rs` embute ícone e versão no `openreel.exe` via `winresource`; o workflow baixa o FFmpeg shared do BtbN FFmpeg Builds e o inclui no MSI/ZIP; `packaging/windows/openreel.wxs` gera o `.msi` com WiX v3 (candle/light).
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
| `F1` | Abrir Ajuda e Sobre |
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
  effects.rs       Filtros de cor, fades, transições, chroma key, keyframes e efeitos de áudio
  media.rs         ffprobe, miniaturas, waveform, preview em streaming via FFmpeg
  export.rs        ExportOptions, MP4/MP3/GIF, hardware accel, progresso e cancelamento
  text_render.rs   Rasterização de textos/legendas em PNG transparente (ab_glyph)
  captions.rs      SRT parse/write, posições e paleta de cores
  autocaption.rs   Legendas automáticas locais com whisper.cpp (download + SHA-256 + transcrição)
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

- Transições cruzadas `xfade` funcionam entre clipes consecutivos da trilha principal com sobreposição; transições de glitch/templates e xfade em overlays ainda não.
- Máscaras de forma disponíveis: círculo, oval, arredondado e diamante; polígonos customizados e remoção de fundo por IA ainda não (há chroma key por cor).
- Keyframes cobrem transformação/opacidade de overlays; keyframes de texto, filtros de cor, volume e efeitos ainda não têm UI dedicada.
- Uma trilha por tipo (Vídeo, Overlay, Texto, Legendas, Áudio); múltiplas lanes de overlay/áudio ainda não. O ducking automático usa 35% fixo (sem curvas de atenuação).
- Sem biblioteca de músicas/figurinhas, armazenamento em nuvem/colaboração ou recursos de IA generativa (geração de imagens/vídeos/avatares).
- A transcrição automática requer download do modelo Whisper na primeira utilização (Rápido 81 MB, Melhor 264 MB, Máximo 539 MB) e roda em CPU local; a velocidade depende do hardware.
- No Linux, o app usa `xdg-desktop-portal` para diálogos; o pacote `.deb` foi gerado com compressão zstd (suportada em Debian/Ubuntu modernos).

OpenReel é um projeto independente e não é afiliado ao CapCut/ByteDance nem ao OpenCut.
