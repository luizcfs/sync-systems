<div align="center">

# 💧 SyncSystems

**Ecossistema ultra-leve em Liquid Glass & Dynamic Droplet para conectar macOS, Windows 11, SteamOS e Android.**

[![Tauri v2](https://img.shields.io/badge/Tauri-v2-24C8DB?style=flat-square&logo=tauri&logoColor=white)](https://v2.tauri.app/)
[![Rust](https://img.shields.io/badge/Rust-Core-000000?style=flat-square&logo=rust&logoColor=white)](https://www.rust-lang.org/)
[![React + TypeScript](https://img.shields.io/badge/UI-Liquid%20Glass-56CCF2?style=flat-square&logo=react&logoColor=white)](https://react.dev/)
[![Installer Size](https://img.shields.io/badge/Installer-~2.5%20MB-34D399?style=flat-square)](#pegada-de-recursos)
[![License: MIT](https://img.shields.io/badge/License-MIT-blue.svg?style=flat-square)](./LICENSE)

</div>

---

## ✨ Visão Geral

O **SyncSystems** nasceu para unificar quatro mundos diferentes no dia a dia — **macOS (Apple Silicon)**, **Windows 11 Desktop**, **SteamOS (Steam Deck OLED)** e **Android** — sem consumir centenas de megabytes com runtimes pesados.

Construído sobre **Tauri v2** (backend assíncrono em **Rust** + WebView nativa do sistema operacional), traz a estética **Liquid Glass** e uma **Gota Dinâmica (Dynamic Island / Notch)** consistente nos três sistemas desktop, enquanto conversa com dispositivos Android aproveitando protocolos abertos já consagrados na comunidade (**LocalSend**, **KDE Connect**, **`scrcpy`/ADB** e **OpenMTP**).

```mermaid
flowchart LR
    subgraph Ecossistema["Rede Local (mDNS Zero-Config + Cross-Subnet + Tailscale)"]
        Mac["💻 macOS (Apple Silicon)"]
        Win["🖥️ Windows 11 (Gaming Host)"]
        Deck["🎮 SteamOS (Steam Deck OLED)"]
        Android["📱 Android (LocalSend / KDE Connect)"]
    end

    Mac <-->|"Arquivos em Streaming + Clipboard"| Win
    Mac <-->|"mDNS + HTTP Stream"| Deck
    Deck <-->|"Wake-on-LAN + Sunshine / Moonlight"| Win
    Android <-->|"Multicast LocalSend v2 / ADB"| Mac
```

---

## 🚀 Principais Funcionalidades

- **💧 Janela Gota no Topo (*Dynamic Island / Notch*):**
  - Pílula fluida acoplada ao topo central do monitor que redimensiona sua área clicável dinamicamente (`44px` em repouso → `168px` expandida), **sem bloquear cliques** no restante da tela.
  - **Dropzone Instantâneo:** arraste qualquer arquivo para cima da Gota e solte sobre o sistema de destino para enviar imediatamente.
- **🪟 Painel Principal em *Liquid Glass*:**
  - Translucidez com refração sutil, bordas especulares e física elástica de mola aplicadas igualmente no macOS, Windows 11 e SteamOS.
- **📋 Clipboard Unificado & Arquivos sem Limite de RAM:**
  - Envie seu `Cmd+C` / `Ctrl+C` atual com 1 clique entre plataformas.
  - Servidor `axum` em *streaming* assíncrono: transfere arquivos de múltiplos gigabytes direto para `Downloads/SyncSystems` mantendo uso constante de memória.
- **🎮 Validador & Launcher de Game Streaming (*Sunshine / Apollo ↔ Moonlight*):**
  - Verifica se o Host possui **Sunshine** ou **Apollo** ativo (portas `47984`, `47989`, `47990`) e se o cliente possui **Moonlight** instalado.
  - **Smart Wake & Stream:** dispara **Wake-on-LAN** para ligar o PC Host desligado, aguarda o serviço de captura responder na rede e inicia a transmissão do Moonlight automaticamente.
  - **Instalação Assistida em 1 Clique:** atalhos integrados via `winget` (Windows), `brew` (macOS) e `flatpak` (SteamOS).
- **📱 Ponte Android Inteligente:**
  - Escuta anúncios multicast do **LocalSend v2** (`224.0.0.167:53317`) nativamente em Rust + integração rápida com **KDE Connect**, espelhamento de tela via **`scrcpy`** e **OpenMTP** (USB no macOS).

---

## ⚡ Pegada de Recursos

Projetado com `lto = true`, `codegen-units = 1`, `opt-level = "s"` e `strip = true`:

| Métrica | Valor Real Medido |
| :--- | :--- |
| **Instalador Windows x64 (`.exe` NSIS)** | **`~2,51 MB`** |
| **Binário Nativo Descompactado** | **`~6,77 MB`** |
| **Memória RAM em Execução (Idle)** | **`~37 MB`** |
| **Bundle Frontend (JS + CSS gzip)** | **`~62 KB`** |

---

## 🔒 Privacidade por Padrão

Nenhum IP residencial, nome interno ou endereço físico (`MAC Address`) fica salvo no código-fonte. Todas as preferências de hosts fixos e endereços *Wake-on-LAN* ficam armazenadas exclusivamente na máquina do usuário em:

```text
~/.syncsystems/peers.json
```

O repositório também inclui um utilitário Python *zero-dependency* ([scripts/wake_host.py](./scripts/wake_host.py)) que lê automaticamente o `peers.json` local para acordar seu host principal via terminal quando desejar:

```bash
python3 scripts/wake_host.py
# Ou passando explicitamente:
python3 scripts/wake_host.py AA:BB:CC:DD:EE:FF 192.168.1.255
```

---

## 🛠️ Como Executar e Compilar

### Pré-requisitos (Máquina de Desenvolvimento)
- **Node.js 22+** (`npm`)
- **Rust Stable** (`rustc` + `cargo`)
- Dependências nativas de WebView da plataforma ([guia Tauri v2](https://v2.tauri.app/start/prerequisites/))

### Desenvolvimento & Testes Locais
```bash
# Instalar dependências do frontend
npm install

# Rodar testes unitários do núcleo em Rust (Wake-on-LAN, sanitização, protocolos)
cd src-tauri && cargo test && cd ..

# Abrir em modo desenvolvimento (Gota + Hub)
npx tauri dev

# Gerar instalador otimizado de produção
npx tauri build
```

### Build Automatizado Multiplataforma (GitHub Actions)
O workflow [`.github/workflows/release.yml`](./.github/workflows/release.yml) compila simultaneamente os pacotes prontos para uso sem exigir compiladores instalados nos dispositivos finais:
- **macOS Apple Silicon (`M1..M5`):** `SyncSystems_aarch64.dmg`
- **Windows 11 (`x64`):** `SyncSystems_x64-setup.exe`
- **SteamOS / Linux (`x64`):** `SyncSystems_amd64.AppImage` *(ideal para o filesystem imutável do Steam Deck)*

> **Nota para macOS (Apps sem certificado pago Apple Developer ID de \$99/ano):**
> Ao baixar o `.dmg` pelo navegador e arrastar para `/Applications`, o Gatekeeper adiciona a flag de quarentena. Caso o macOS bloqueie a primeira abertura, rode uma única vez no Terminal:
> ```bash
> xattr -cr /Applications/SyncSystems.app
> ```

---

## 📂 Arquitetura do Projeto

```text
SyncSystems/
├── src/                        # Interface React + TypeScript
│   ├── styles/liquid-glass.css # Design System Liquid Glass & animações elásticas
│   ├── windows/DropletWindow.tsx # Gota / Dynamic Island no topo da tela
│   └── windows/HubWindow.tsx   # Painel completo de controle e diagnóstico
├── src-tauri/                  # Backend nativo em Rust (Tauri v2)
│   └── src/
│       ├── discovery/          # mDNS (_syncsystems._tcp) + Multicast LocalSend + Peers
│       ├── transfer/           # Servidor HTTP Axum em streaming + Clipboard Sync
│       └── integrations/       # Wake-on-LAN, Sunshine/Apollo, Moonlight & Ponte Android
├── scripts/
│   └── wake_host.py            # CLI leve de Wake-on-LAN sem dependências
└── .github/workflows/
    └── release.yml             # CI/CD para macOS (.dmg), Windows (.exe) e SteamOS (.AppImage)
```

---

## 📄 Licença

Distribuído sob a licença [MIT](./LICENSE).
