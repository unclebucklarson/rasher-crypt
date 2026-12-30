# Rasher Crypt

A classic-style file manager that encrypts, decrypts, compresses and extracts
files and folders. Runs on Linux, Windows and macOS.

We wrote this tool for ourselves and are making it available to everyone for free.

> **Beta.** This program is new and has not had an independent security
> review. It is tested on Linux. On Windows and macOS it passes compile checks but
> has not been run yet. Try it on copies first, and keep a backup of anything
> important.

## Download

Ready-made copies for Windows, macOS and Linux are on the
[Releases page](https://github.com/unclebucklarson/rasher-crypt/releases) as soon as
a version is published. Unpack the file and start the program; there is nothing to
install. Needs Windows 10, macOS 11, or a Linux from 2024 (such as Ubuntu 24.04) or newer.

`SHA256SUMS.txt` lets you check that a download arrived undamaged.

## Build and run

Install Rust from <https://rustup.rs>, then in this folder:

    cargo run --release

The finished program is `target/release/rasher-crypt` (`.exe` on Windows). It is
a single file you can copy anywhere. Build it once on each system you use.

Run the tests with `cargo test`.

## If Windows or macOS warns you

The program is free, so we do not pay for the certificates that would identify us
to Windows and macOS. Expect a warning about an unknown or unverified developer
the first time you open a copy you downloaded. That warning is normal here, but it
also means your computer cannot tell you who made the file. Only use copies from
[this project's own page](https://github.com/unclebucklarson/rasher-crypt), or
build it yourself as described above.

- **Windows:** choose *More info*, then *Run anyway*.
- **macOS:** try to open it once, then go to *System Settings > Privacy & Security*
  and choose *Open Anyway*.

## What it makes

| You encrypt        | You get                       |
|--------------------|-------------------------------|
| `Diary.txt`        | `Diary.txt.age`               |
| the folder `Taxes` | `Taxes.folder.tgz.age`        |

Encryption is the open [age](https://age-encryption.org) format with a password,
through the `age` Rust library. Nothing about it is home-made, and you do not
depend on this program to get your files back. With the official `age` tool:

    age -d -o Diary.txt Diary.txt.age
    age -d Taxes.folder.tgz.age | tar xz

Tick *Hide the name* when encrypting and the result is called `Locked` instead. The
real name is stored inside, and comes back when you decrypt.

### If your fingers slipped

Typing a password twice does not catch the same slip made twice. So before an original
is deleted, Rasher Crypt offers to show you what you really typed.

If a password you are sure of does not work, *Try common typing slips* tries it as if
Caps Lock had been on, or a hand had been one key over (on a US keyboard). There is no
back door involved: it only makes the guesses you could make yourself.

### Peek: look, then lock again

Double-click an encrypted file (or choose *Peek*) to look at it without decrypting it
for good. A private temporary copy opens in its usual program. Close that program and
choose *Lock*, and the copy is deleted. If you changed it, you can save the changes
back into the encrypted file; that is checked before the old version is replaced.

The program you view a file with may keep traces of its own, such as a "recent files"
list. While a file is open, anyone at your computer can read it.

### Compressing, with or without pieces

*Compress* can make one file, or pieces of a size you choose, such as small enough
to email. A set of pieces goes in its own folder. Tick *Protect with a password*
to encrypt as well.

| Choice                | Opens with                                   | Good to know |
|-----------------------|----------------------------------------------|--------------|
| Separate zips         | anything that opens zip files                | Each opens on its own. Not available with a password. |
| Numbered pieces       | Rasher Crypt, 7-Zip, or by joining them yourself | Every piece is needed. Comes with a checklist file. |
| Rasher Crypt format   | Rasher Crypt only                            | Every piece is needed. Pieces may be renamed. |

*Split* cuts up a file you already have. *Join* puts pieces back together, and says
which piece is missing or damaged. *Extract* and *Decrypt* also work directly on
any one piece, as long as the others are in the same folder.

The Rasher Crypt format is a convenience, **not protection**: anyone can download
this program. Only a password protects the contents. Each piece also stores the
original file name, even if you rename the piece.

By hand on Linux and Mac:

    cat Photos.zip.[0-9]* > Photos.zip
    sha256sum -c --ignore-missing Photos.zip.checklist.txt   # Linux: check the pieces

Some mail systems block attachments they cannot scan, including encrypted ones.
Never send the password together with the files.

## Safety rules

- Existing files are never overwritten. A name like `Diary (2).txt` is used instead.
- "Delete the original" first reads the new copy back and compares it with the
  original byte for byte. If anything differs, nothing is deleted.
- A wrong password, damaged file or cancelled job leaves no partial output.

## What it does not protect against

- **A forgotten password.** There is no recovery.
- **Names.** The name of an encrypted file or folder stays visible. Names of
  files *inside* an encrypted folder are hidden.
- **Undelete tools.** Deleted originals are not wiped, and on SSDs they cannot
  be wiped reliably. Full-disk encryption covers this.
- **Copies elsewhere**, such as backups, cloud sync, thumbnails and
  "recent files" lists.
- **Someone deleting the encrypted files**, or installing a keylogger. Give
  other people their own user account without administrator rights.

## What it stores about you

Only what it needs to clean up after an interruption, in a folder of its own:

|         | Unfinished jobs                              | Peek copies, while open |
|---------|----------------------------------------------|-------------------------|
| Linux   | `~/.local/share/rasher-crypt`                | `~/.cache/rasher-crypt` |
| Windows | `%LOCALAPPDATA%\rasher-crypt`                | `%LOCALAPPDATA%\rasher-crypt` |
| macOS   | `~/Library/Application Support/rasher-crypt` | `~/Library/Caches/rasher-crypt` |

If the computer loses power or the program crashes, temporary copies may be left behind,
and they can be readable. The next time you start Rasher Crypt it finds them and offers
to delete them.

There is no log and no history, on purpose. A list of what you encrypted, and when,
would tell a snoop where to look. Passwords are never stored.

## Plans and license

Planned features are in [BACKLOG.md](BACKLOG.md).

Licensed under the [Apache License 2.0](LICENSE). It comes with no warranty.
