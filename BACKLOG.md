# Backlog

Ideas for later versions, roughly in order. Nothing here is promised.

## Before offering downloads

- [ ] Run and test on real Windows and macOS computers.
- [ ] Build Linux, Windows and macOS versions automatically on GitHub, with
      tests and checksums. (Set up as plain builds; not yet proven to work.)
- [ ] Include the license notices of the libraries and fonts we ship.
- [ ] Check dependencies for known security problems on every build.

## Next

- [x] **Split into pieces of a chosen size**, with Split and Join commands, and a
      Compress window with a name, piece size and password.
- [x] Peek: look at an encrypted file, then lock it again.
- [x] Rename, delete and new folder.
- [x] Option to hide the names of encrypted files and folders.
- [x] Find and clean up readable leftovers after a crash or power cut.
- [x] Show the password once before deleting originals, warn about Caps Lock, and
      try common typing slips when a password does not work.
- [ ] Lock automatically after some time without use while peeking.

## Decided against

- **Paid code signing.** The program is free, so the yearly cost is not justified.
  The README explains the warnings instead.
- **Uploading to cloud storage.** Rasher Crypt stays offline and never handles
  account keys. Its encrypted files and pieces can be uploaded with any
  provider's own app.
- **A log or history.** A list of what was encrypted, and when, would tell a snoop
  where to look.
- **A second or default password.** It would be another way in, and could be mistyped
  just like the first. Catching typing slips solves the real problem.
