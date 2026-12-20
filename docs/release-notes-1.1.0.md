# Orpheus 1.1.0

Network share passwords now live in your desktop keyring.

## What's new

### Share passwords in your keyring
* Passwords for SMB network shares are kept in the desktop keyring: GNOME Keyring, KWallet
  (Plasma 6, or 5.97 and later) and KeePassXC all work, as does anything else that provides the
  [freedesktop Secret Service](https://specifications.freedesktop.org/secret-service-spec/latest/).
  They appear in your keyring manager (Seahorse, KWallet Manager) as "Orpheus: smb://...".
* **Nothing to do when upgrading.** Passwords saved by 1.0.0 move from
  `~/.config/orpheus/credentials.toml` into the keyring the first time they're needed, and the
  file is deleted once it's empty.
* **No keyring? No change.** Without one, passwords are kept in that file, readable only by you,
  as before. If a keyring is there but refuses (for example, you close its unlock prompt), the
  password is saved in the file instead and Orpheus tells you so.
* If your keyring is locked, your desktop's usual unlock prompt appears the first time Orpheus
  needs a password. Passwords are loaded in the background, so the window never freezes while it
  waits for you.
* Removing a share deletes its password from the keyring and the file.
* **Settings > Network** says which of the two is in use.

### Flatpak
* The manifest allows the app to talk to the keyring (`--talk-name=org.freedesktop.secrets`).
  SMB shares themselves are still unavailable in the Flatpak (see Known limitations).

## Upgrading

```sh
cd Orpheus
git fetch --tags
git checkout v1.1.0
./install.sh
```

Settings, the library and playlists from 1.0.0 carry over unchanged.

## Known limitations
* In the Flatpak, SMB shares aren't available (libsmbclient isn't in the runtime); mount the
  share and add it as a folder instead.
* Orpheus doesn't create a keyring if you have none set up; it uses the private file instead.
  Once your desktop has a default keyring, the next time Orpheus needs a share password it
  moves it there.
* Tested against GNOME Keyring. KWallet and KeePassXC use the same standard interface, but
  reports from those desktops are welcome.

Full list of changes: [CHANGELOG.md](https://github.com/TenaciousGee/Orpheus/blob/v1.1.0/CHANGELOG.md).

## Licence
Orpheus is free software under the
[GNU General Public License, version 3 or later](https://www.gnu.org/licenses/gpl-3.0.html).
