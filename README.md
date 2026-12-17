# Engramstack

A self-hosted tracker for a household's digital music collection. It reads your music and never
changes it. It does not download or play audio.

Working now: accounts, libraries, scanning, cover art, the collection and artist pages,
MusicBrainz matching, Subsonic servers as a source, followed artists, listening status,
wishlist, new releases, notifications, store links, upgrade suggestions, vinyl and CD,
cover choice.

The words it uses, and what MusicBrainz calls them, are in the [glossary](GLOSSARY.md).

## Install

Needs Docker with Compose on the host.

1. Mount your music on the host. For an SMB share, in `/etc/fstab`:

   ```
   //nas/music /mnt/music cifs ro,credentials=/etc/smb-music.cred,uid=1000,gid=1000,iocharset=utf8,_netdev,nofail 0 0
   ```

2. In `docker-compose.yml`, set the music folder: the left side of `/mnt/music:/music:ro`.
   Then copy `stack.env.example` to `stack.env` and set `POSTGRES_PASSWORD` and
   `MUSICBRAINZ_CONTACT` (see Matching).
3. Start it: `docker compose --env-file stack.env up -d`. This downloads the published image
   (x86 and ARM). To update later, run `docker compose pull` and then the same command. In
   Portainer, enter the variables on the stack's page: it writes `stack.env` itself.
4. Open `http://<host>:25282` (or the `PORT` you set in `stack.env`) straight away
   and create the admin account. The first visitor becomes the admin.
5. In Settings, add a library (a folder in your music directory) and choose who it belongs to.

Keep it on your LAN or VPN. It serves plain HTTP; put it behind a TLS proxy before exposing it
any further, and set `COOKIE_SECURE=true` in `stack.env`.

If the share is mounted or remounted after the container started, restart the app:
`docker compose restart app`. Until then it sees an empty folder, and scans stop without
removing anything.

There is no user to set. The app runs as the user and group that own the music folder, or as
1000 where that is root, and never as root itself. Restart it if the ownership changes.

## Scanning

- Runs when a library is added, on the schedule in Settings (every 6 hours by default) and on
  demand. Only new or changed files are read.
- A scan stops, changing nothing, if the folder is missing or empty, or if more than 20% of
  the files have vanished. "Scan and accept removals" overrides this.
- Albums are grouped by MusicBrainz release ID when tagged, otherwise by album, album artist
  and folder.
- Covers: `cover`, `folder` or `front` (`.jpg`, `.png`, `.webp`) beside the tracks, else the
  embedded picture. Limits are 5000 x 5000 pixels and 5 MB, adjustable in Settings.
- Symlinks are not followed. Problems are listed per library in Settings.

## Subsonic servers

Anyone can connect their own account on a Subsonic-compatible server in Settings (tested with
gonic). The app lists albums and songs and fetches covers; it never asks for audio.

- Enter the address as the app container reaches it. `localhost` is the container itself.
- The account is private to you, including from admins. Its password is stored encrypted, with
  the key in the cache volume: if that volume is lost, enter the password again.
- An album on both disk and server is shown once, from disk.
- A server that is unreachable, empty or suddenly much smaller changes nothing.
- Syncs run on the same schedule as folder scans. A changed cover may be missed if the server
  keeps the same cover ID.
- Use HTTPS, or keep the server on a network you trust: the sign-in travels with each request.

## Following and new releases

- Artist pictures come from TheAudioDB, looked up by MusicBrainz ID. Where it has none, one of
  the artist's album covers is shown. Each artist's page links to the picture's source.
- Every album artist in your collection is followed, except "Various Artists". Their
  discographies come from MusicBrainz, so only matched artists have one.
- "New" means released after you started following. Albums you own start as listened.
- "Add to New" on any other release keeps it on your New page until you have listened to it.
  "Remove from New" takes it off again, and a followed artist does not bring it back.
- Settings apply to all your artists; each artist page can override them.
- Add any other artist on the Artists page by searching MusicBrainz. Releases out after you add
  them count as new. Remove one there while none of your albums is by them.
- Followed artists are checked again every three days.
- An artist's page lists their newest 50 releases that are not in your collection, with a note
  saying so. A box at the end shows 50 more at a time, and a box beside the heading finds any
  release by title, however old. Anything you have wishlisted, owned or given a status stays listed.
  Every three days, an artist with over 100 releases is checked by asking MusicBrainz only for
  the count, and for releases from the newest year held on if it went up. The whole list is read
  again if the count fell, if fewer turned up than were added, or after a month.
  Artists who have released nothing in the last five years are checked every two weeks instead.

## Buying, upgrades and covers

- Releases link to Bandcamp and Qobuz: the album's own page if MusicBrainz knows it,
  else the artist's, else a search. The Qobuz search address could not be tried from the build
  machine.
- An upgrade is an official edition with recordings none of yours has, under names you do not
  already have that often, so clean edits do not count. Each album has a switch
  for this check, and it can also be set per artist or altogether. The Upgrades page can be
  filtered by album or artist, and an album's own Upgrades settings list its editions with the
  tracks each would add, linked to MusicBrainz.
- Albums in your libraries are digital. Vinyl, CD and cassette can be recorded as well, or
  instead for an album you have no files of. Either way it is in your collection, and counts as
  listened to unless you say otherwise.
- Covers: yours first by default, or the Cover Art Archive's, or the largest. An album's page
  offers covers from other editions. Deezer, iTunes and Discogs are not searched.
- Searching ignores case, accents and punctuation, and forgives a slip in a word of four letters
  or more ("avtarium" finds Avatarium). Every word has to match. Track titles must be typed
  exactly, apart from case, accents and punctuation, as there are too many of them to compare
  loosely.

## Notifications

Each person sets these up in Settings: a private RSS feed, and push to ntfy, Discord or any
address that accepts JSON.

- A release is sent once per address, on or soon after its release day. Failures are retried.
- More than five at once arrive as one message.
- Only releases found after an address was added are sent to it.
- Links in messages use the address you had the app open at when you set them up.
- The server posts to whatever address a signed-in person enters, including addresses on your
  network (that is how a local ntfy works). Only give accounts to people you trust with that.

## Tracks and extras

- Untagged, unnumbered videos beside an album are kept as its extras. Nothing plays them.
- When the edition is known and all its tracks are there, the other songs become extras. With
  no edition picked, every song is a track.
- "Tracks and extras" in an album's settings moves a file either way, and it stays there after
  rescans.

## Matching

Albums are matched against MusicBrainz, which needs no account or key but asks every app to
say how to reach whoever runs it. Put an email address or URL in `MUSICBRAINZ_CONTACT`; it is
sent with each request. Without it, matching is off. The app needs outgoing HTTPS to
musicbrainz.org, coverartarchive.org, archive.org, theaudiodb.com and r2.theaudiodb.com.

- Albums tagged with MusicBrainz release IDs (Picard does this) match on the ID, up to 100 to a
  request. Their track credits follow afterwards, one album at a time.
- Others are searched for by title and artist, and accepted only if the title, artist, track
  count and track names all agree. The rest appear under Review.
- On an album page you can pick another edition, search, paste a release link from musicbrainz.org, or
  leave it unmatched. Your choice is kept through rescans.
- Matching runs in the background at about one request a second. Tagged albums are matched in
  minutes; the artists' releases, credits and other editions of a few thousand albums take a few
  hours more. Progress is in Settings.
- A matched album that MusicBrainz credits to several artists is filed under each of them, and
  each is followed. Stop following one in that artist's settings. The line under the cover stays
  as your tags have it.
- Albums without a cover on disk get one from the Cover Art Archive. Composers come from
  the matched release where the tags have none.

## Known limits

- An album that is in two of your libraries shows twice.
- A match you chose for an album without MusicBrainz tags is lost if you rename its folder or
  change its title or album artist tags.
- At most 100 editions of an album are listed.
- No way yet to reset a forgotten password from outside the app.

## Backup

The database holds accounts and history; the cache can be rebuilt. The cache also holds the key
for saved server passwords, which would then need entering again.

```
docker compose exec db pg_dump -U engramstack engramstack > engramstack.sql
```

## Development

Everything runs in containers. To run your own build, `docker build -t
ghcr.io/underpath/engramstack .` and then `docker compose --env-file stack.env up -d`. Server tests
need a throwaway Postgres:

```
docker network create es-test
docker run -d --name es-test-db --network es-test -e POSTGRES_PASSWORD=test postgres:17-alpine
docker run --rm --network es-test -v "$PWD/server":/app -w /app \
  -v es-cargo:/usr/local/cargo/registry -v es-target:/target -e CARGO_TARGET_DIR=/target \
  -e TEST_DATABASE_URL=postgres://postgres:test@es-test-db/postgres rust:1.100-alpine cargo test
```

Every push to master publishes the image as `latest` and under its version, taken from
`server/Cargo.toml`. Every push bumps the version, in `server/Cargo.toml` and `Cargo.lock`, and in
`web/package.json` and `package-lock.json`: the minor number for something new, the patch number
for a fix. Settings → About shows it.

Web type check and build:

```
docker run --rm -v "$PWD/web":/app -v es-node:/app/node_modules -w /app node:24-alpine \
  sh -c 'npm ci && npm run build'
```
