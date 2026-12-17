# <img src="docs/icon.png" width="48" alt=""> Sixify for iFruit

Browse your Plex music library on the GTA VI phone, queue a few tracks, then put the phone away. The music keeps playing. The same download includes a standalone Windows player.

**[Download v0.1.3 for Windows x64](https://github.com/Bentley734/Sixify-PC/releases/download/v0.1.3/Sixify-PC-v0.1.3-win64.zip)** · [Install in VODKA](#install-in-vodka) · [Upgrading](#upgrading) · [Desktop only](#desktop-only) · [Controls](#controls) · [Screenshots](#screenshots)

![Now Playing in Vice Pink Dark, Songs in Golden Hour and Settings in Liquid Glass Dark](docs/preview.png)

*Screens captured from the Windows app with a sample library.*

## New in v0.1.3

Sixify opens directly in your saved theme. The shared phone renderer skips the splash screen and supports a fourth tile for GameShark when you have it installed. You can still pin an icon or let it follow your theme.

Upgrading from Spotify PC? Your queue, settings and Plex connection stay in `mods\Plexify`.

![Sixify home screen icons in the light and dark versions of iPhone, Liquid Glass, Golden Hour and Vice Pink](docs/pc-spotify-icons.png)

## Before you start

- **Music** comes from your own Plex Media Server. You need a music library, the server URL and a Plex token. No Spotify account is required.
- **Audio** goes to your default Windows device. The car radio plays separately. Turn it off to hear only your Plex music. Use up or down on Now Playing to adjust the player volume.
- **In-game support** targets Windows x64, VODKA 0.7.0–0.7.3 and GTA VI 1.0.2.1 (title image `b99f876b74d4a77f`). The emulator and video player are optional.

## Install in VODKA

You can install [Digamma PC v0.5.5](https://github.com/Bentley734/Digamma-PC/releases/tag/v0.5.5), Sixify v0.1.3, Netsix v0.1.4 and GameShark v0.2.0 in any order. They share one `mods\Digamma.dll`. Each app is optional. Use the current installers so older versions do not replace the shared file.

1. Download [Sixify-PC-v0.1.3-win64.zip](https://github.com/Bentley734/Sixify-PC/releases/download/v0.1.3/Sixify-PC-v0.1.3-win64.zip) from the [release](https://github.com/Bentley734/Sixify-PC/releases/tag/v0.1.3) and extract the entire ZIP into its own writable folder **outside VODKA**. GitHub’s source archives omit the compiled players.
2. Close GTA VI, VODKA and the standalone player. If you have the old `mods\Spotify.dll` phone renderer, move that file outside `mods` first. Keep your existing player folders.
3. Open PowerShell in the extracted folder containing `Install.ps1`. Preview the changes with the first command, then install with the second.

   ```powershell
   .\Install.ps1 -WhatIf
   .\Install.ps1
   ```

   The default location is `%LOCALAPPDATA%\VODKA`. For a portable installation, add `-VodkaDir 'D:\VODKA'` to both commands, using your own path to the folder containing `vodka.exe`.

4. [Connect to Plex](#connect-to-plex) in the **installed** `mods\Plexify` folder.
5. Enable **Digamma.dll** in VODKA's native mods and start the game. Only installed players get a tile.
6. Open the phone, select the **Sixify** icon and press **A**. Press **X** for Library, choose **Songs** with left or right, then press **A** on a track.

Press **B** on Now Playing to close the player while the music continues. To stop the music and keep the queue, choose **Settings → Stop playback**. Opening the app requires selecting its phone icon.

## Upgrading

Run the [installer](#install-in-vodka) over your existing VODKA installation. Keep `mods\Plexify` in place. Your Plex connection, queue, volume, theme, icon, shuffle and repeat settings stay intact. The installer backs up the previous `mods\Plexify\Spotify.exe`. Update any shortcuts to open `mods\Plexify\Sixify.exe`.

**Sixify works on its own.** Sixify and [Netsix PC v0.1.4](https://github.com/Bentley734/Netsix-PC/releases/tag/v0.1.4) include the same `mods\Digamma.dll`. Run each installer from its own folder to update both apps. Keep only one copy of `Digamma.dll` enabled. Digamma games and saves, Netsix preferences and the separate Custom Radio plugin stay in place.

**Playing a video in Netsix** pauses Sixify automatically. When you leave the video, Netsix resumes only the music it paused.

## Desktop only

Extract the Windows ZIP to a writable folder. [Connect to Plex](#connect-to-plex) in the extracted `mods\Plexify` folder and run `Sixify.exe` there, beside `Player.dll`. You can skip VODKA and the installer.

Only one player can use a folder at a time. Close the desktop player before using the same folder on the phone. After the phone app has opened, it keeps the folder until the game exits.

## Connect to Plex

1. In `mods\Plexify`, copy `plex.txt.example` to `plex.txt`. Show file extensions in Explorer to avoid creating `plex.txt.txt`. If you already have a working file, keep it. When this file is absent the app also checks the older `mods\Spotify\plex.txt` location.
2. Open the copy in a text editor. Replace the example URL and token with your own, save the file, then open the app. If it is already open, choose **Settings → Sync library** or press **R**.

```ini
url=https://plex.example.com:32400
token=YOUR_SERVER_TOKEN
library=
section_id=
playlist=
playlist_id=
limit=0
```

**Keep `plex.txt` private.** Never include your token in a screenshot, bug report or URL. Enter just the server origin, without `/web` or a query string. Use HTTPS with a trusted certificate when available. Plain HTTP sends your token and media without encryption. Use it only on a trusted private network.

Leave the optional fields blank to use the library named Music, the sole music library, or all accessible music libraries when there is no unique match. To narrow the list, set `library` or `section_id`. A playlist name or ID takes precedence and preserves the playlist order and duplicates. A limit of `0` loads up to 120,000 tracks.

The player streams MP3 files directly. For other formats, allow your Plex server to transcode music to 320 kbps MP3. Cover art and metadata load in the background.

## Controls

| Action | Keyboard | Controller |
| --- | --- | --- |
| Switch tab | Tab or Shift+Tab | RB or LB |
| Select or change a setting | Arrows, Enter | D-pad, A |
| Go back | Backspace | B |
| Play or pause | Space | Menu |
| Library or Settings from Now Playing | X or Y | X or Y |
| Choose transport control | Left or right, Enter | Left or right, A |
| Previous or next on Now Playing | [ or ] | Select ⏮ or ⏭ with the D-pad, then A |
| Volume on Now Playing | Up or down | D-pad up or down |
| Change library section | Left or right | D-pad left or right |
| Jump by page | Page Up or Page Down | Hold D-pad up or down to scroll |
| Filter by letter from Library | Y | Y |
| Open Search keyboard from Search | Y | Y |
| Enter search | Type letters, digits and spaces, then Enter | D-pad and A, X deletes, Y submits |
| Add a song or remove a queue entry | X | X |
| Move a queue entry | Y, arrows, Enter | Y, D-pad, A |
| Cycle theme | T | Settings → Menu style |

Back from Now Playing or **Esc** closes the phone view. Music continues while hidden. **Esc** exits the desktop app. On the desktop, click a tab, section, song, control or theme swatch. Shift-click a song to queue it or a queue entry to remove it. Scroll to move and right-click to go back. The phone leaves both sticks and analog triggers with the game. The standalone desktop player can use LT and RT to skip tracks or jump by page.

## Screenshots

### Choose a theme or a fixed icon

From **Now Playing**, press **Y** to open **Settings**. Select **Menu style** and use left or right to preview the eight themes. New installations start in **Vice Pink Dark**. Sixify opens directly in your saved style. You can return to the player without interrupting your music.

Move down to **App icon**. Use left or right to pick a fixed design, or select the link symbol for **Match theme**. On desktop you can click a swatch. The header previews your selection immediately. If iFruit still shows the previous icon, close and reopen the phone. Sixify, Netsix and Digamma remember their choices separately.

![The App icon row and icon picker in each of the eight Sixify themes](docs/icon-picker.png)

### Library and search

The sample catalog shows how to get connected, reorder a queue and search by title, artist or album.

![Connect to Plex, Up Next, the on-screen keyboard and search results](docs/screens.png)

![The Songs list across four light themes and their four dark variants](docs/library.png)

## Troubleshooting

- **Unrecognized shared renderer** — The installer stops before changing files. Check for a newer release first. If you choose to replace a custom build, close VODKA, move only `mods\Digamma.dll` to a backup folder outside `mods` and rerun the installer. Keep all player folders in place.
- **Missing tile** — Check that `mods\Digamma.dll` is enabled and `mods\Plexify\Player.dll` exists. If an older installer has replaced the shared renderer, rerun the current installer and restart VODKA. Check `digamma.log` beside VODKA for startup messages.
- **Empty library** — Confirm that you edited the installed copy of `plex.txt`, check the server address and library selection, then run **Sync library**.
- **No sound** — Check the status under the progress bar, player volume, default Windows device and Windows volume mixer. The player works with the vehicle radio off.
- **Saved preferences** — Theme, icon choice, volume, shuffle and repeat live in `settings.txt`. Up to 256 explicit queue entries are saved as track IDs in `queue.txt` for the current server. The installer leaves these files, Digamma games and saves, and the separate Custom Radio plugin in place.
- **Rollback** — Close the game and player. When the installer replaces files, it creates a dated `Plexify-backup-*` folder under VODKA. Follow its `Restore.txt` to recover the previous files. A fresh install with no replaced files has no backup. If you remove the music player, keep the shared `Digamma.dll` when you still use Digamma, Netsix or GameShark.

## Build and test

Use a clone of this repository or the `source` folder in the Windows ZIP. Use Python 3.10+, Pillow, LLVM-MinGW, Rust MSVC and Visual Studio C++ build tools on x64 Windows. In the source folder, populate the Rust dependency cache once if needed. The phone build runs offline.

```powershell
cargo fetch --locked --manifest-path paired\Cargo.toml
python build_pc.py --toolchain C:\llvm-mingw\bin --test --package
```

Use `--desktop` without `--package` for the Windows player alone. The shared host uses the included artwork. With `..\Digamma\build\pc\Digamma\Player.dll` present the suite also runs tests with both players. The build writes players to `build\mods`, screenshots to `build\preview` and the Windows ZIP to `build`.

The default tests use synthetic media, temporary settings, a simulated Windows audio device, a local HTTP server and disposable installations. They never contact a personal Plex server. The separate opt-in `tests/live_test.c` reads a small library page and decodes eight seconds to memory. The tests do not launch GTA VI or verify audio on your device. See [NOTICE.txt](NOTICE.txt) for credits and [LICENSE](LICENSE) for terms.

## Credits

The library and queue come from Bentley734’s Plexify. Thanks to hadobedo for FruityFish, mastersword64 for the original radio research and David Reid for dr_mp3. The shared phone renderer builds on aaddrruuss’s [larp-phone-mod](https://github.com/aaddrruuss/larp-phone-mod) and ReVIctory. See [NOTICE.txt](NOTICE.txt) for the audio credits, licenses and source links.
