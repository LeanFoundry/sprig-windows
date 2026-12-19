# Sprig

Sprig is a small, keyboard-friendly web browser for Windows 11. It is written in Rust and renders pages with the Microsoft Edge WebView2 runtime that ships with Windows, so the release `sprig.exe` is about 2.5 MB.

![Sprig with one tab: tabs, address field and window buttons share a single row](docs/images/minimal.webp)

Website: <https://leanfoundry.github.io/sprig-windows/>

## Features

- **One-row layout.** Tabs, navigation buttons and window controls share one row, leaving the rest of the window to the page. Set `"one_row": false` in `settings.json` for a separate tab row.
- **Address field inside the active tab.** The tab shows the page title; click it or press `Ctrl+L` to edit the address. A star in the field bookmarks the page.
- **Tabs.** Drag to reorder or out into a new window, `Ctrl+Tab` switches in most-recent order, `Ctrl+K` searches open tabs, and inactive tabs sleep after 30 minutes to free memory.
- **Site search.** Type a keyword, a space and your query in the address field: `w` searches Wikipedia, `yt` YouTube, `gh` GitHub. Add your own in Settings > Browsing.
- **Split view.** Two tabs side by side in one window (`Ctrl+Alt+N`).
- **Spaces and profiles.** Spaces keep separate sets of tabs in one window (`Alt+1`..`Alt+9`). Profiles keep separate settings, history, extensions and logins.
- **Web apps.** Install a site as an app with its own window, taskbar button and Start menu shortcut.
- **Chrome Web Store extensions.** Paste a store address or extension ID in Settings > Extensions. Sprig offers uBlock Origin Lite once.
- **Page tools.** Reader view (`Ctrl+Shift+R`), dark pages per site (`Ctrl+Shift+D`), hide an element per site (`Ctrl+Shift+H`).
- **Privacy.** Tracking parameters such as `utm_source` are stripped from copied links. Autoplay is blocked until you click play. Site permissions are remembered per site.
- **Import** bookmarks and history from Chrome, Edge, Brave, Vivaldi and Opera (not passwords).
- **Theme:** System, Light or Dark.
- **Automation.** `--remote-debugging-port` lets Playwright and Puppeteer connect over the DevTools Protocol.
- **Rebindable shortcuts** in Settings > Keyboard.

| Several tabs | Address in the tab |
| --- | --- |
| ![Six tabs open](docs/images/tabs.webp) | ![The address field opened inside the active tab](docs/images/address.webp) |
| **Split view** | **Dark theme** |
| ![Two pages side by side](docs/images/split.webp) | ![Dark tab strip](docs/images/dark.webp) |

## Requirements

- Windows 11 (build 22000 or later), 64-bit.
- Microsoft Edge WebView2 Runtime. Windows 11 includes it.

## Install

Download from the [Releases](../../releases) page:

- `sprig-vX.Y.Z-windows-x64.zip`: portable `sprig.exe`, `WebView2Loader.dll`, license files.
- `sprig-setup-vX.Y.Z.exe`: installer.
- `SHA256SUMS`: checksums. In PowerShell, compare `(Get-FileHash <file>).Hash` with the file's line.

The files are not code-signed, so Windows SmartScreen warns on first run: choose **More info**, then **Run anyway**.

- **Portable:** put `sprig.exe` and `WebView2Loader.dll` in one folder and run `sprig.exe`. Data goes to `data\` next to the exe, or to `%LOCALAPPDATA%\Sprig` if that folder is not writable.
- **Installer:** `sprig-setup.exe` installs per user into `%LOCALAPPDATA%\Programs\Sprig` and adds `uninstall.exe`. It needs no administrator rights.

To make Sprig the default browser, open Settings > General > Default browser.

## Command line

```text
sprig.exe [options] [address ...]
```

Each address opens in a new tab: a web address, a file path or words to search for. If Sprig already runs on the same profile, the addresses open in that window.

| Option | Effect |
| --- | --- |
| `--user-data-dir=<folder>` | Keep all data in `<folder>`. Profiles live in `<folder>\profiles\<name>`. |
| `--profile-directory=<name>` | Use profile `<name>` instead of `Default`. |
| `--app-id=<id>` | Open the installed web app `<id>` in its own window. |
| `--remote-debugging-port=<n>` | Accept DevTools Protocol clients on port `n`; `0` picks a free port and writes it to `DevToolsActivePort` in the profile folder. |
| `--` | Treat everything after it as addresses. |
| `-h`, `--help`, `--version` | Print help or version. |

Sprig uses Chrome's flag spellings and ignores other `-` flags, so Chrome shortcuts and scripts work unchanged.

## Keyboard shortcuts

| Action | Keys | Action | Keys |
| --- | --- | --- | --- |
| New tab | `Ctrl+T` | Search tabs | `Ctrl+K` |
| New window | `Ctrl+N` | Recent tab | `Ctrl+Tab` |
| Close tab | `Ctrl+W` | Tab 1-8 / last | `Ctrl+1`..`Ctrl+8` / `Ctrl+9` |
| Reopen closed tab | `Ctrl+Shift+T` | Space 1-9 | `Alt+1`..`Alt+9` |
| Address field | `Ctrl+L` | Split with new tab | `Ctrl+Alt+N` |
| Find in page | `Ctrl+F` | Close split | `Ctrl+Alt+W` |
| Bookmark | `Ctrl+D` | Reader view | `Ctrl+Shift+R` |
| History | `Ctrl+H` | Dark page on site | `Ctrl+Shift+D` |
| Settings | `Ctrl+,` | Hide an element | `Ctrl+Shift+H` |
| Zoom in / out / reset | `Ctrl+=` / `Ctrl+-` / `Ctrl+0` | Full screen | `F11` |
| Reload / hard reload | `Ctrl+R` / `Ctrl+F5` | Quit | `Ctrl+Shift+Q` |

## Build

You need the Rust GNU toolchain (`x86_64-pc-windows-gnu`, set in `.cargo/config.toml`) and MinGW-w64 (`windres.exe`, `ar.exe`) on `PATH`.

```powershell
# Release build of the browser into dist\ (sprig.exe + WebView2Loader.dll)
.\scripts\build.ps1

# Debug build
cargo build -p sprig-app
```

To build the installer, copy `dist\sprig.exe` and `dist\WebView2Loader.dll` into `crates\sprig-installer\payload\`, then run:

```powershell
cargo build --release -p sprig-installer
```

## Tests

```powershell
# Unit tests
cargo test --workspace

# End-to-end tests drive the real app over a named pipe (Python 3, standard library only)
$env:SPRIG_EXE = "dist\sprig.exe"
python tests\test_split.py
```

Each end-to-end test sets `SPRIG_PROBE=<world>`, which gives the app a throwaway data folder at `%LOCALAPPDATA%\Sprig (<world>)` and opens the test pipe `\\.\pipe\sprig-bench-<world>`. Your real data folder is never touched.

## Releases

Pushing a tag `vX.Y.Z` that matches `version` in `Cargo.toml` runs [`.github/workflows/release.yml`](.github/workflows/release.yml). It builds the browser and the installer, runs the unit tests, and publishes the zip, the installer and `SHA256SUMS` as a GitHub release. It needs no secrets.

## Repository layout

| Path | Contents |
| --- | --- |
| `crates/sprig-app` | The browser: windows, tabs, the browser UI (`ui/`), page tools, DevTools port |
| `crates/sprig-core` | Settings, session, history, bookmarks, import, paths, command-line flags |
| `crates/sprig-engine` | WebView2 glue: events, keys, extensions, tab sleep, browsing data |
| `crates/sprig-ext` | Chrome Web Store: CRX3 download and verification, unpacking, updates |
| `crates/sprig-installer` | Per-user installer and uninstaller (`sprig-setup.exe`) |
| `third_party/winit-0.30.13` | winit 0.30.13 with a fix for a deadlock when the taskbar restarts |
| `tests/` | End-to-end tests and their pipe client (`sprig_bench.py`) |
| `scripts/build.ps1` | Release build into `dist\` |
| `docs/images/` | Screenshots used in this README |
| `.github/workflows/release.yml` | Release build for version tags |

## License

MIT; see [LICENSE](LICENSE). Sprig includes code adapted from evergreen-browser; see [NOTICE](NOTICE).
