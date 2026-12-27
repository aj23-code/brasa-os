# Brasa account and cloud (idea, not started)

An idea for later, to be picked up as its own piece of work. Nothing here is
built yet.

## The idea

An optional account similar to an Apple ID, run as a self-hosted system rather
than a company's cloud: whoever wants it runs the server side themselves, on a
NAS, a home server or a VPS. The account says who you are, and behind it each
person gets their own storage and data (which devices are on the account,
syncing, and more). It ties Brasa devices together (Blaze, Forge, Spark,
phones) the way Apple's devices work together.

Builds on an earlier direction in the README: the **save store**, an optional
server program deployable on a NAS or a VPS (without it, saves stay on the
device; the server's own operating system isn't part of this repo). The account
service below would grow out of it, keeping the same rule: optional, and
runnable anywhere.

## Decided so far

- **Local accounts stay the base.** Every person has a normal local account, as
  now. A Brasa account is optional and linked on top (at the end of the
  installer or in Settings; sign out any time, keeping the local account and its
  files). No account at all is fully supported.
- **Logging in works with either password:** the local one, or the Brasa
  account's. The Brasa password is checked against the server when it can be
  reached, and against a copy cached securely after the last successful online
  login when it can't. Logging in never depends on the server being up.
- **Self-hosted**, not a third-party cloud.

## Leaning

- **Identity server: Kanidm over authentik.** Kanidm is one Rust program with
  its own database (authentik needs PostgreSQL and Redis as well), much lighter
  on a small server, and it comes with a PAM/NSS client that does the
  either-password login and offline caching. Brasa itself should only speak
  standard OpenID Connect, so either server (or another) works.
- **Reaching devices anywhere: Headscale** (self-hosted Tailscale coordination
  server), signing in through the identity server. Every device on the account
  joins a private WireGuard network, at home or away; only Headscale's entry
  point faces the internet.

## Sketch

On the server (containers):

| Piece | Does | Use or build |
|---|---|---|
| Kanidm (or authentik) | The account: sign-in, two-factor, family members | Use |
| Headscale | Private network between the account's devices | Use |
| Brasa account service | Devices and their keys, sync state, settings, saves, "where is my device" | Build (Rust) |
| Storage | Each person's files on the server's storage | Thin layer of our own, or an existing file-sync server |
| Photos | Photo library | Immich (signs in through the identity server) |

On each Brasa device:

- A **background service built into the desktop** (not an app): signs in once,
  registers the device and its key under the account, joins the private
  network, and syncs. Offline first: everything works with the server down and
  catches up later.
- In the shell: clipboard across devices (the Super+V history), phone
  notifications in Brasa's popups, "send to device", continuing a game or file,
  unlocking with the phone. In Settings: an Accounts/Devices page.
- Separate apps: a phone app (Android first; iPhones allow little in the
  background), and big features that want their own window (game library and
  saves across devices, browsing files remotely).

## Details to work out

- The keyring (oo7) is unlocked by the login password: with two passwords its
  key must open with either (stored wrapped by both).
- Two-factor at the login screen: a second step in brasa-greeter.
- A computer is only as safe as the weaker of the two passwords; say so when
  linking.
- Encryption at rest on the server (the server can't read the data, like
  Apple's Advanced Data Protection) versus being able to recover lost keys.
- Off-site backup of the server, since the account becomes where
  everything lives.
- One person's devices, or family accounts too.
- Phones: speak KDE Connect's protocol (works with an existing, mature Android
  app, under Brasa's own name and design) or a protocol of our own.
