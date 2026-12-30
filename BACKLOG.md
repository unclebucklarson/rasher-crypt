# Backlog

Ideas for later versions, roughly in order. Nothing here is promised.

## Before offering downloads

- [ ] Run and test on real Windows and macOS computers.
- [x] Build Linux, Windows and macOS versions automatically on GitHub, with
      checksums.
- [ ] Include the license notices of the libraries and fonts we ship.
- [ ] Check dependencies for known security problems on every build.

## Next

- [ ] **Split into pieces of a chosen size**, for example to email a large item.
  - Should work for compressed *and* encrypted output.
  - Offer common sizes. Email attachments grow by about a third in transit, so a
    25 MB mail limit means pieces of about 18 MB.
  - Joining must notice missing, damaged or out-of-order pieces.
  - Prefer plain numbered pieces (`.001`, `.002`), so they can also be joined
    without this program.
- [ ] Rename, delete and new folder.
- [ ] Option to hide the names of encrypted files and folders.

## Later

- [ ] **Cloud archive**: archive locally, then upload to storage of the user's choice.
  - Start with S3-compatible object storage, which many providers offer, then
    add others such as Azure and Google Cloud behind the same interface.
  - Always encrypt before upload. The provider must never see readable data.
  - Keep access keys in the system's own password store, never in a plain file.
  - Resume interrupted uploads, and verify the upload before offering to delete
    anything local.
  - Restoring matters as much as uploading: browse, download and decrypt.

## Decided against

- **Paid code signing.** The program is free, so the yearly cost is not justified.
  The README explains the warnings instead.
