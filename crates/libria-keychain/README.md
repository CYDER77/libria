# libria-keychain

The LibrIA secret store adapter. It implements the `SecretStore` port of
`libria-application` on the operating system's keychain, through the
[`keyring`](https://crates.io/crates/keyring) crate (version 4). No type of
keyring appears in its public API: callers only see `KeychainStore` and the
port's own types.

## What it does

- `KeychainStore::new(service)` names the entry; nothing is opened until the
  port is called. The desktop app uses "LibrIA", and "LibrIA (development)"
  for its debug builds.
- One entry holds the user's Hugging Face token with its account's name and
  whether it may read gated repositories, so that the app can say whose it
  is without asking Hugging Face.
- `read`, `save` and `delete` go to the keychain of the system:

  | System  | Keychain                                                       | Tried |
  |---------|----------------------------------------------------------------|-------|
  | Linux   | the Secret Service (GNOME Keyring, KWallet, KeePassXC)         | GNOME Keyring |
  | Windows | Credential Manager                                             | not yet |
  | macOS   | Keychain                                                       | not yet |

- Failures become the port's errors: `Unavailable` when the system has no
  keychain, `Locked` when the user did not unlock it, `Failure` for the rest.
  None of them carries the secret, nor does the log.

## Design choices

- **Nowhere else.** Without a keychain the token is not kept at all: no
  file, encrypted or not, stands in for it, since its key would have to be
  kept somewhere too.
- **Once per process.** keyring looks for the keychain at the first call and
  keeps the answer. A keychain started after LibrIA is seen at its next start.
- **A keychain protects from other users and from a stolen disk, not from
  the user's own programs.** On Linux, any program of the session can read an
  unlocked keyring. A read-only token limits what such a program could do.

## Tests

`just test` checks the translation of the entry and of the errors, and that a
system without a keychain says so (a process apart, without the session's
bus, on Linux). `just test-keychain` runs the port's contract suite on the
system's own keychain, which must be unlocked, and checks that the token never
reaches the log, at its most talkative level.
