# The app gallery

A short list of apps, each read and tried by a maintainer, that people can add
from **Apps → Gallery** or from a `conduit://app/<slug>` link.

## What is trusted

The list is signed with a key only the owner has. Conduit holds the public half
(`apps/desktop/src-tauri/gallery.pub`) and refuses a list it didn't sign. The
list carries the sha256 of every package, so one signature covers them all, and
the website that serves the files doesn't have to be trusted.

- Conduit never goes back to an older list than the newest it has seen, because
  replaying an old one would undo a block.
- It fetches the list only when someone opens the gallery, follows a link or
  adds an app. There is no background check. Local-only mode turns it off.
- A gallery app follows the same rules as one from a file: it can only ask for
  the sites and abilities it declares, and each asks on first use.

With an empty `gallery.pub`, a build has no gallery and doesn't show the tab.
The same goes for a build with its own update server (`CONDUIT_UPDATE_BASE`):
it can name its own gallery with `CONDUIT_GALLERY_BASE` and
`CONDUIT_GALLERY_PUBKEY`.

## The key

    pnpm gallery key

Do this once, in your own terminal; it asks for a password. The private key goes
to `~/.conduit-gallery/gallery.key`. Back it up with its password. Never put it in
this repository, on a server or in CI: whoever has it can publish an app to
everyone. Commit `gallery.pub`.

Losing the key means shipping a release with a new public key; copies that
haven't updated keep the last list they have.

## Publishing an app

An app is a folder, `gallery/<slug>/`:

- `index.html`: the page, with its `conduit-network` and `conduit-capability` tags.
  Those tags are the list of sites and abilities; there is no second one.
- `app.json`: `name`, `description`, `icon`, `category`, `version`, `author`,
  `license` (`MIT`), and optionally `inputs`, `changes` and `locales`
  (`{ "de": { "name", "description", "changes" } }`).

Then:

1. `pnpm gallery review <slug>` shows what it can ask for, the lines worth
   reading first, and the difference from the published version. It stops on
   things that must be fixed. It never approves anything: read the source and use
   the app.
2. `pnpm gallery build` writes the packages and the list to sign.
3. `pnpm gallery sign` asks for the key's password and puts the signed list with
   the packages, in the website's `public/gallery`.
4. `pnpm gallery verify`, then deploy the website.

A published version never changes. To change an app, raise its version.

## Withdrawing a version

Add it to `gallery/blocked.json`, then build, sign and deploy:

    [{ "slug": "focus-timer", "version": "1.0.0", "reason": "why" }]

Publish a fixed version too, or remove the app's folder. Conduit stops opening
the withdrawn version, also where it was added from a file, once it has fetched
the new list. People keep what the app stored. A block can't be lifted.
Someone who never opens the gallery doesn't get the block.
