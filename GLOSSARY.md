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

## In the code

The database and the API keep MusicBrainz's names: `release_group_id` is an album, `release_id`
is an edition, and `/api/releases/{id}` takes a release group.
