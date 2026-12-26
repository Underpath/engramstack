# Glossary

The words Engramstack uses, on screen and in its documents, and what MusicBrainz calls the same
things. Use these when writing anything a person reads.

| Here | Means | In MusicBrainz |
|---|---|---|
| **Album** | One album you have or could have, whatever version of it. An EP or single counts as one. | Release group |
| **Edition** | One version of an album, with its own track list, country, date and format. | Release |
| **Release** | Something that has come out: an album, EP or single, in a list that mixes them. Also when it came out. | Release group (and its first release date) |
| **Release type** | Album, EP or single, and kinds such as compilation or soundtrack. | Release group primary and secondary types |
| **Track** | An entry on an edition's track list. | Track (on a medium) |
| **Recording** | One performance or mix, which many editions can share. Used in Settings for studio and live, and otherwise only inside the app. | Recording |
| **Hidden track** | Music before the first track of a disc. Counts as a track of the edition. | Pregap track |
| **Extra** | A file kept with an album that isn't one of its tracks, such as an additional track or a video. | None |
| **File** | What is on your disk, whether it is a track or an extra. | None |
| **Artist** | A person or group credited on an album or track. | Artist |
| **Composer** | Who wrote a track. | Composer relationship of the work |
| **Listened** | You have heard the album and said so. Every album you track is either unlistened or listened to, unless you add statuses of your own. | None |
| **Wishlist** | Albums you want to own. | None |
| **Artist name** | The name an artist is shown under, everywhere. By default it is the name on their newest album, so a band that renamed itself shows its new name. On the artist's page, Settings, you can keep another: a name on one of their albums, or the name or another name MusicBrainz lists. It is the artist's, so everyone sees it. | Artist name, and its aliases |
| **Set aside** | An album you do not own, listened to and decided against. It stays on its artist's page, and leaves the collection views. | None |
| **Following** | Whether new releases by an artist are picked up for you, and shown on New. You can follow an artist or not, whatever you own by them. | None |

## How the words are used

- **Release** never means one particular version: that is an **edition**. The exception is text
  about MusicBrainz's own pages, such as "paste a release link from musicbrainz.org", where the
  word is MusicBrainz's.
- **Track** is only a noun. To keep a release on your New page is to **add it to New**, and to
  take it off is to **remove it from New**.
- **Matched** means the app knows which album on MusicBrainz yours is. The edition may still be
  unknown, shown as **Edition not known**.
- **Upgrades** are editions of an album you own that have more tracks than yours.
- **Collection** is the albums you have. A **library** is a folder or server they are read from.
- **New** is only for albums you have not listened to. Listening to one takes it off New: you
  then wishlist it, set it aside, or already own it.
- **Set aside** needs a listen first, and never applies to an album you own: owning always wins.
  Setting aside is not the same as **Remove from New**, which only stops tracking an album.
- An artist is **not followed** when you stopped following them, or when you set an album of theirs
  aside and own nothing by them. Their metadata is no longer refreshed. Only the **Follow new
  releases** switch on their page follows them again. The Artists page's **Show** menu has
  **Collection** (artists you own music by), **Following** (artists you follow, including those
  you added by name), **Not followed**, **Set aside** and **Everything**.

## In the code

The database and the API keep MusicBrainz's names: `release_group_id` is an album, `release_id`
is an edition, and `/api/releases/{id}` takes a release group.
