# My WinRust changes

Personal changes on top of [WinRust](https://github.com/Lemxy/WinRust) **v0.8.3**. This is not the official project.

## What is different

- **Second monitor:** resting the mouse on an app shows its live window previews, as on the main bar.
- **Second monitor:** the hidden icons arrow looks like the main bar's and opens the hidden icons there. Right click chooses that monitor's own icons.
- A menu of the bar no longer closes unseen when another window takes the focus back just as it opens (`MENU_SETTLE` in `fly.rs`).
- **Second monitor:** right click opens the same menus as on the main bar (empty spot, app, Start, clock).
- **App badges:** the red dot or count an app puts on its button (from upstream 0.8.4, #541), in its own 16 px size; apps no longer get an error for it.
- **Second monitor:** buttons and tray icons have the main bar's spacing.
- **Clipboard history (Win+V):** shows Windows' own history, with images, instead of only the texts copied since the bar started.
- **Win+E, Win+D, Win+I and friends** are handled in one place, so a plain E after a click on the bar no longer opens the file
  manager. This is [pull request 593](https://github.com/Lemxy/WinRust/pull/593) by theguy000, not merged upstream yet.
- **System icons:** even gaps between language, wifi, volume, battery and clock.
- **Desktop:** the icons no longer scroll up and lose their top row when a monitor is unplugged or a label is long. They follow the icon size set in Windows (48 px by default, was a fixed 32), with labels at Windows' size, and the desktop no longer crashes at start while it reads icons.
- **Task Manager:** comes back to a connected screen when the monitor it was last on is gone. It opens in front of the other windows instead of behind them.
- **Quick settings:** no live captions tile.
- **File manager:** uses the icon of Windows' own Explorer, copied from the local PC by `explorer-icon.ps1`.
- **Build:** `topbar`, `reshell`, `rtaskmgr-win32` and `rust-explorer` also build with the GNU/LLVM toolchain, without Visual Studio.
- **`settings/`:** my bar settings (24 px app icons, Windows 11 dark style, tile order, hidden buttons).

## Build and install

WinRust v0.8.3 has to be installed already.

```bash
bash custom/build.sh        # Git Bash, no admin
```
```powershell
powershell -ExecutionPolicy Bypass -File custom\install.ps1            # as administrator
powershell -ExecutionPolicy Bypass -File custom\install.ps1 -Restore   # back to the original programs
```

`build.sh` needs either Rust with the MSVC build tools on PATH, or a `toolchain` folder next to the repository holding
Rust for `x86_64-pc-windows-gnullvm` (`rustup`, `cargo`) and [llvm-mingw](https://github.com/mstorsjo/llvm-mingw) unpacked in `mingw`.

`install.ps1` turns WinRust's automatic updates off, because an update would replace these files.

## Protection

```powershell
powershell -ExecutionPolicy Bypass -File custom\protect.ps1 -Save      # as administrator, after every install or change
```

copies the installed programs, tasks and settings to `C:\Program Files\WinRust-backup` and excludes exactly those program files
from Microsoft Defender, which has mistaken the WinRust installer for a trojan. **Repair WinRust** in the Start menu (or
`protect.ps1 -Restore`) puts back whatever is missing; `protect.ps1 -Unprotect` removes the exclusions.

## Moving to a newer WinRust

`main` follows the original project. Sync it, install that WinRust release, then rebase this branch on the release's tag
(`git rebase --onto vX.Y.Z v0.8.3 my-changes`), delete `custom/out` and `custom/backup`, and build and install again.
