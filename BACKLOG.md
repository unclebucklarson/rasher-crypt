# Backlog

Ideas for later versions, roughly in order. Nothing here is promised.

## Before offering downloads

- [ ] Run and test on real Windows and macOS computers.
- [x] Build Linux, Windows and macOS versions automatically on GitHub, with
      checksums.
- [ ] Include the license notices of the libraries and fonts we ship.
- [ ] Check dependencies for known security problems on every build.

## Next

- [x] **Split into pieces of a chosen size**, with Split and Join commands, and a
      Compress window with a name, piece size and password.
- [ ] Rename, delete and new folder.
- [ ] Option to hide the names of encrypted files and folders.

## Decided against

- **Paid code signing.** The program is free, so the yearly cost is not justified.
  The README explains the warnings instead.
- **Uploading to cloud storage.** Rasher Crypt stays offline and never handles
  account keys. Its encrypted files and pieces can be uploaded with any
  provider's own app.
