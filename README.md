# Rasher Crypt

A classic-style file manager that encrypts, decrypts, compresses and extracts
files and folders. Runs on Linux, Windows and macOS.

We wrote this tool for ourselves and are making it available to everyone for free.

> **Early release.** This program is new and has not had an independent security
> review. It is tested on Linux. On Windows and macOS it passes compile checks but
> has not been run yet. Try it on copies first, and keep a backup of anything
> important.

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

## Safety rules

- Existing files are never overwritten. A name like `Diary (2).txt` is used instead.
- "Delete the original" first decrypts the new file and compares it with the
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

If the computer loses power mid-job, a hidden `.rasher-...` file or folder may be
left behind. It can hold readable data, so delete it.

## Plans and license

Planned features are in [BACKLOG.md](BACKLOG.md).

Licensed under the [Apache License 2.0](LICENSE). It comes with no warranty.
