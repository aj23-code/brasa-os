# Privacy check

What a Brasa machine contacts on its own, what was turned off, and what was
kept on purpose. First done 2026-12-15, after Plasma was removed; do it again
when apps or services are added.

## How it was checked

The configuration was read for anything that reaches out (time sync, name
announcing, update checks, app sources), then the test VM was watched with
`tcpdump` (in the plain desktop's test tools): every name looked up and
every new connection, for five idle minutes after login and then with
Firefox and the Store opened for the first time.

```bash
sudo tcpdump -l -n -i any 'port 53 or port 123 or port 5353 or (tcp[tcpflags] & tcp-syn != 0 and tcp[tcpflags] & tcp-ack == 0)' > /tmp/net.log &
grep -oE '(A|AAAA)\? [^ ]+' /tmp/net.log | cut -d' ' -f2 | sort -u
```

## Brasa itself

Idle, Brasa contacted nothing. At boot it syncs the clock and fetches
Flathub's list of apps; those and the rest it does are:

| What | Contacts | Why it stays |
|---|---|---|
| Clock (systemd-timesyncd) | `*.nixos.pool.ntp.org` | The time has to be right (certificates, logs). Only the time is asked for |
| Flathub (`brasa-flathub`, daily refresh, the Store) | `dl.flathub.org` | The app source. Sends nothing about the person; the Store also loads app pictures from it while browsing |
| The Store, browsing | `raw.githubusercontent.com` | Some apps' pictures, which their makers host on GitHub (Firefox's screenshots, for one). The Store fetches the pictures of the apps on its Explore page when it opens. Pinned down 2026-12-29: the Store was the only program that connected |
| Local names (Avahi) | the local network only | Looks up printers and other machines' `.local` names. **Changed:** this computer announces its own name only when SSH is on (`brasa.ssh.enable`), the one thing that needs it |

Not present: no NetworkManager connectivity check (NixOS sets none), no
location service (geoclue off), no automatic firmware or system update
checks, no crash reporting.

Only when the person asks (Settings > Updates, added 2026-12-17):

| What | Contacts | Notes |
|---|---|---|
| Check for updates (`brasa-update`) | `github.com` / `api.github.com` (nixpkgs' newest version), then `cache.nixos.org` (the packages) | Nothing about the person is sent |
| Firmware check and update (fwupd) | `cdn.fwupd.org` (LVFS's list and the firmware) | No reports are uploaded (`--no-unreported-check`; fwupd's refresh timer is off) |

Kept on this computer only: the clipboard history (cliphist, `~/.cache/cliphist`,
everything copied, including passwords, until cleared in Super+V). Printing
looks for printers on the local network only (Avahi).

## Firefox

On first start Firefox looked up about twenty Mozilla, Google and other
names. **Changed** through Firefox's policies (`programs.firefox.policies`
in `modules/desktop/brasa-session.nix`):

| Turned off | Was contacting |
|---|---|
| Telemetry and usage pings | `incoming.telemetry.mozilla.org` |
| Studies, recommendations, "more from Mozilla", first-run pages | `firefox.settings.services.mozilla.com` and the welcome pages |
| Sponsored shortcuts, stories and ads on the new tab | `ads.mozilla.org` |
| Working out the country | `location.services.mozilla.com` |
| The new tab's default shortcut sites, fetched before anyone asks (now from Mozilla's remote settings, so `browser.topsites.useRemoteSetting` too) | YouTube, Reddit, Wikipedia |
| Pocket, sponsored and "improve suggest" in the address bar | Mozilla's suggestion services |

Kept, because they do something for the person:

| Kept | Contacts |
|---|---|
| Safe Browsing (warnings about harmful sites; checks hashed lists, not addresses) | `update.googleapis.com` and Google's Safe Browsing lists |
| Wi-Fi sign-in page detection (hotels, trains) | `firefox-portal-detection.com` |
| Push notifications, for sites the person allows | `push.services.mozilla.com` |
| The video-call codec (OpenH264), downloaded once | `ciscobinary.openh264.org` |
| Add-on, certificate and blocklist checks (remote settings carry security blocklists) | `addons.mozilla.org`, `aus5.mozilla.org`, `content-signature-2.cdn.mozilla.net`, `firefox.settings.services.mozilla.com` |
| The DRM module streaming sites need (Widevine), downloaded once | `edgedl.me.gvt1.com` |

## Checked again

With the policies, a fresh Firefox profile looked up only the kept services
above and `www.google.com` (its search engine, contacted ahead of a search):
no telemetry, ads, location, first-run pages or shortcut sites. The
shortcut-site setting was tried in a throwaway profile; the rest in a fresh
VM.

## Decided

- **Firefox's search engine** stays Google, which Firefox also contacts
  ahead of any search. Another default (DuckDuckGo, say) would be one
  policy line if that changes.
- **Safe Browsing** stays on (decided 2026-12-29): the harmful-site warnings
  are worth it, and Google sees only shortened hashes of addresses that
  match its lists, not the sites visited.

## Not decisions, but worth knowing

- **Steam** (Blaze) talks to Valve whenever it runs, as it must.
- **Flatpak apps** each contact whatever they contact; Flathub's pages say
  what each app is allowed.
