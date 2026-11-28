<picture>
  <source media="(prefers-color-scheme: dark)" srcset="shots/banner-dark.webp">
  <img src="shots/banner-light.webp" alt="Navision: Ubuntu, run by AI">
</picture>

**[Navision website](https://snemesh.github.io/navision/)** · [Install on Ubuntu](#install-on-ubuntu) · [Remote Navision for Mac](#remote-navision-for-mac) · [All builds](https://github.com/snemesh/navision/releases) · [Українською](#українською) · [Po slovensky](#po-slovensky)

> **Beta 1, the first public beta.** Some things may not work yet. If something breaks,
> [tell us in issues](https://github.com/snemesh/navision/issues).

Navision is a desktop for Ubuntu with its own Wayland compositor. An assistant on your own
Claude Code or Codex subscription writes code and runs the system: "install Docker", "what
is loading the server", "fix the test". This repository holds the website and ready builds;
the source code is in [snemesh/navision-source](https://github.com/snemesh/navision-source). CI builds them from changes that
passed every check.

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="shots/desk-dark.webp">
  <img src="shots/desk-light.webp" alt="The Navision desktop: top bar, Settings with the first-run welcome, and the Dock">
</picture>

## Install on Ubuntu

Ubuntu Server or Desktop **26.04, x86_64**, with an AMD, Intel or NVIDIA graphics card. One
command in a terminal:

```sh
curl -fsSL https://github.com/snemesh/navision/releases/download/latest-main/install.sh | sh
```

It asks for your `sudo` password. The installer looks at the machine and sets up:

- the Ubuntu packages that are missing (PipeWire, Xwayland, portals, fonts…);
- the NVIDIA driver and `nvidia-drm.modeset=1` on NVIDIA machines (`--no-gpu-driver` leaves them alone);
- Navision itself in `/usr/lib/novaos` and its services;
- sign-in: its own login screen on Ubuntu Server, or an entry in the GDM/SDDM session list on Ubuntu Desktop;
- Google Chrome, Claude Desktop and Claude Code (`--no-extras` skips them).

At the end it tells you what to do next, usually reboot and sign in. On first sign-in
Settings → Accounts opens: that is where you sign in to Claude and enter your keys. Running
the same command again updates the system.

### Offline

On another machine download [the archive](https://github.com/snemesh/navision/releases/download/latest-main/novaos-x86_64.tar.gz)
and [install.sh](https://github.com/snemesh/navision/releases/download/latest-main/install.sh),
copy both over and run `sh install.sh --file novaos-x86_64.tar.gz`. Ubuntu packages still come
from apt.

### Uninstall

From a text console (Ctrl+Alt+F2), not from inside Navision:

```sh
sudo novaos-setup remove              # the system, its services and sign-in
sudo novaos-setup remove --packages   # and the packages the installer added
```

## Remote Navision for Mac

**[Download RemoteNavision.dmg](https://github.com/snemesh/navision/releases/download/remote-navision-latest/RemoteNavision.dmg)**
(macOS, Apple Silicon, preview)

Navision runs on an Ubuntu server without a graphics card, and your Mac draws the whole
interface: the Dock, windows, menus and animations respond instantly, even over the network.

1. Open the dmg and drag Remote Navision to Applications. The build is not notarized, so
   macOS refuses to open it the first time: press Open Anyway in System Settings → Privacy &
   Security, or run
   `xattr -dr com.apple.quarantine "/Applications/Remote Navision.app"`.
2. Install Navision on the server with the same command as [above](#install-on-ubuntu)
   (the app's Deploy button does not work for you yet: in the published builds it takes the
   server's source from a private repository).
3. Sign in to the server with an SSH key, no password (`ssh-copy-id user@server`), and open
   UDP ports 60100–60199 on it.

## What's inside

- **Assistant.** Claude Code in a window, not a terminal: chat with projects and history. The
  official CLI of your agent does the work: Claude Code, Codex, OpenCode, Gemini CLI.
- **Agents and root.** An agent's root command goes through a password window that shows it
  in full. Your own local LLM by address and key, jobs on a schedule.
- **Voice.** Dictation into any field, answers read aloud and conversation with the assistant.
- **Monitoring, Terminal, Files, Editor, Disks, Screenshots and screen recording.**
- **Smooth and frugal.** A frame only when something changes and on vblank; an idle desktop sleeps.
- **Apps and games.** Chrome, Claude Desktop, Steam with game mode, Wine.

The interface of Navision itself is in Russian for now; the screenshots show it as it is.

<img src="shots/brain-light.webp" alt="The Assistant window: projects on the left, an answer with links to a screen recording">

## Source and licence

Navision is Fair Source, not open source. Its code is public at
[snemesh/navision-source](https://github.com/snemesh/navision-source) under the
[Functional Source License 1.1, ALv2 Future License](LICENSE) (SPDX `FSL-1.1-ALv2`):

- **You may** use, copy, modify and redistribute it for any purpose other than a competing
  use. Your own internal use, non-commercial education and research are named in the licence.
- **You may not** make it available to others in a commercial product or service that
  substitutes for Navision, substitutes for any other product or service we offer using
  Navision that exists when we make that version available, or offers the same or
  substantially similar functionality.
- **Two years after we make a version available**, that version also comes under the
  Apache License 2.0, without that limit.

This is a summary; the [licence text](LICENSE) is what counts. Navision comes as is, without
warranty, and the licence gives no right to the Navision name beyond saying where the
software comes from. We have not yet checked that the public source builds outside our own
build server.

Third-party components keep their own licences, listed in
`licenses/THIRD-PARTY-LICENSES.txt` of the archive and in the Mac app's
`Contents/Resources/licenses`. Claude Code, Codex and the other agents are their makers'
products under their makers' terms: you bring your own subscription, and Navision is not
affiliated with or endorsed by them.

## Українською

**Beta 1, перша публічна бета.** Navision — робочий стіл для Ubuntu 26.04 (x86_64), яким
керує AI-помічник на вашій підписці Claude Code або Codex. Встановлення однією командою:

```sh
curl -fsSL https://github.com/snemesh/navision/releases/download/latest-main/install.sh | sh
```

Клієнт для Mac: [RemoteNavision.dmg](https://github.com/snemesh/navision/releases/download/remote-navision-latest/RemoteNavision.dmg).
Докладніше — на [сайті](https://snemesh.github.io/navision/?lang=uk).

[Вихідний код](https://github.com/snemesh/navision-source) опубліковано як Fair Source, а не open source, за ліцензією
[FSL-1.1-ALv2](LICENSE): ним можна користуватися і змінювати його з будь-якою метою, крім
конкурентного комерційного продукту чи послуги; через два роки після випуску кожна версія
стає доступною і за Apache License 2.0.

## Po slovensky

**Beta 1, prvá verejná beta.** Navision je pracovné prostredie pre Ubuntu 26.04 (x86_64),
ktoré riadi AI asistent na vašom predplatnom Claude Code alebo Codex. Inštalácia jedným príkazom:

```sh
curl -fsSL https://github.com/snemesh/navision/releases/download/latest-main/install.sh | sh
```

Klient pre Mac: [RemoteNavision.dmg](https://github.com/snemesh/navision/releases/download/remote-navision-latest/RemoteNavision.dmg).
Viac na [webe](https://snemesh.github.io/navision/?lang=sk).

[Zdrojový kód](https://github.com/snemesh/navision-source) je zverejnený ako Fair Source, nie open source, pod licenciou
[FSL-1.1-ALv2](LICENSE): môžete ho používať a upravovať na akýkoľvek účel okrem konkurenčného
komerčného produktu alebo služby; dva roky po sprístupnení je každá verzia dostupná aj pod
Apache License 2.0.

Found a bug? [Open an issue](https://github.com/snemesh/navision/issues).
