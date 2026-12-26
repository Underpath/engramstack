export class ApiError extends Error {
  status: number
  constructor(status: number, message: string) {
    super(message)
    this.status = status
  }
}

export async function api<T>(path: string, method = 'GET', body?: unknown): Promise<T> {
  let res: Response
  try {
    res = await fetch(`/api${path}`, {
      method,
      headers: {
        'x-engramstack': '1',
        ...(body !== undefined && { 'content-type': 'application/json' }),
      },
      body: body === undefined ? undefined : JSON.stringify(body),
    })
  } catch {
    throw new ApiError(0, 'Cannot reach the server.')
  }
  const data = await res.json().catch(() => null)
  if (!res.ok) throw new ApiError(res.status, data?.error ?? `The request failed (${res.status}).`)
  return data as T
}

export type User = { id: number; username: string; is_admin: boolean }
export type Session = { user: User | null; setup_required: boolean; version: string | null }

export type AlbumCard = {
  group: string
  id: number
  title: string
  artist_id: number
  artist: string
  year: number | null
  cover_id: number | null
  release_type: string | null
  missing: boolean
}
export type AlbumPage = {
  letters: string[]
  albums: Shelved[]
  total: number
  next: { after_key: string; after_id: string } | null
}
/** One thing in the collection: an album with files, or a release owned only some other way. */
export type Shelved = Omit<AlbumCard, 'id' | 'artist_id'> & {
  id: number | null
  release_group_id: string | null
  /** How it is owned, where there are no files. */
  media: Held | null
  artist_id: number | null
  /** Listened to and set aside, where there are no files. */
  set_aside: boolean
}
export type Track = {
  /** Set for files in the collection. */
  id?: number
  video?: boolean
  /** Kept with the album, but not one of its tracks. */
  extra?: boolean
  /** Whether that is as a person said. */
  moved?: boolean
  disc_no: number | null
  track_no: number | null
  title: string | null
  artist: string | null
  composer: string | null
  duration_ms: number | null
  format: string | null
}
export type Album = AlbumCard & {
  color: string | null
  library: string
  tracks: Track[]
  /** Who it is filed under, in credit order. */
  artists: { id: number; name: string }[]
  release_group_id: string | null
}
export type Artist = {
  id: number
  name: string
  sort_name: string
  albums: number
  mbid: string | null
  /** Their photo, or else a cover of theirs. */
  image_id: number | null
  /** Their photo alone. */
  portrait_id: number | null
  /** A photo may still be on its way. */
  pending: boolean
  followed: boolean
  /** Albums were listened to and set aside, and nothing of theirs is kept. */
  set_aside: boolean
}
export type Scan = {
  status: 'queued' | 'running' | 'done' | 'aborted' | 'failed'
  files_seen: number
  files_checked: number
  files_read: number
  files_removed: number
  message: string | null
  finished_at: string | null
}
export type Library = {
  id: number
  name: string
  kind: 'folder' | 'subsonic'
  path: string | null
  url: string | null
  username: string | null
  members: number[]
  albums: number
  issues: number
  scan: Scan | null
}
export type Settings = {
  max_image_side: number
  max_image_bytes: number
  scan_interval_minutes: number
  max_vanished_percent: number
}

export type Candidate = {
  release_id: string
  title: string
  artist: string
  date: string | null
  country: string | null
  format: string | null
  disambiguation: string | null
  tracks: number
}
type MatchState = 'pending' | 'matched' | 'review' | 'unmatched' | 'rejected'
export type Match = {
  state: MatchState
  source: 'tags' | 'search' | 'manual' | null
  note: string | null
  release_id: string | null
  /** What the album is, even when which edition is not known. */
  release_group_id: string | null
  group_title: string | null
  candidates: Candidate[]
  editions: Omit<Candidate, 'artist'>[]
  enabled: boolean
}
export type Unsettled = {
  id: number
  title: string
  artist: string
  year: number | null
  cover_id: number | null
  tracks: number
  folder: string | null
  note: string | null
  candidates: Candidate[]
}
export type Matching = Record<MatchState, number> & { enabled: boolean; problem: string | null }

export const cover = (id: number, size: 250 | 500 | 1200) => `/api/images/${id}/${size}`

export type Release = {
  id: string
  title: string
  primary_type: string | null
  secondary_types: string[]
  date: string | null
  artist_id: number | null
  artist: string
  cover_id: number | null
  cover_pending: boolean
  album_id: number | null
  partial: boolean
  status_id: number | null
  wishlisted: boolean
  new: boolean
  upcoming: boolean
  wanted: boolean
  held: Held | null
  suggest: boolean
  /** Listened to and decided against. */
  set_aside: boolean
  artist_sort: string
  buy?: Buy[]
  /** Only on the wishlist. */
  wished_at?: string
}
export type Held = 'digital' | 'vinyl' | 'cd' | 'cassette' | 'other'
export type Buy = { store: string; url: string; to: 'release' | 'artist' | 'search' }
export type Upgrade = {
  release_id: string
  title: string
  date: string | null
  country: string | null
  format: string | null
  disambiguation: string | null
  more: number
  tracks: { title: string; note: string | null }[]
}
export type Upgradable = Release & { editions: Upgrade[] }
export type NewReleases = { releases: Release[]; upcoming: Release[] }
export type Status = { id: number; name: string; builtin: 'unlistened' | 'listened' | null }
export type History = { at: string; what: string; note: string | null }
export type ReleaseDetail = {
  release: Release
  history: History[]
  upgrades: Upgrade[]
  /** From MusicBrainz, for a release not in the collection. */
  tracks: Track[]
  tracks_pending: boolean
}

export type Prefs = {
  types: string[]
  extras: string[]
  studio: boolean
  live: boolean
  follow: boolean
  notify: boolean
  upgrades: boolean
}
export type ArtistAbout = {
  id: number
  name: string
  mbid: string | null
  kind: string | null
  country: string | null
  began: string | null
  ended: string | null
  disbanded: boolean
  links: { type: string; url: string }[]
  fetched_at: string | null
  release_count: number | null
  /** Still fetching from MusicBrainz, and not all the releases are here yet. */
  fetching: boolean
  /** Being read again from MusicBrainz right now. */
  refreshing: boolean
  tracked: boolean
  /** Added by name, rather than only found in a library. */
  added: boolean
  /** Not followed because the albums listened to were all set aside. */
  set_aside: boolean
  portrait_id: number | null
  portrait_credit: string | null
  portrait_page: string | null
}
export type FoundArtist = {
  mbid: string
  name: string
  disambiguation: string | null
  kind: string | null
  gender: string | null
  country: string | null
  /** The town or region they started in. */
  from: string | null
  began: string | null
  ended: string | null
  disbanded: boolean
  genres: string[]
  aliases: string[]
  id: number | null
}
/** A name an artist can be shown under, and where it is found. */
export type NameOption = {
  name: string
  /** How many albums in the collection are tagged with it. */
  albums: number
  /** What MusicBrainz calls them. */
  official: boolean
  /** Another name MusicBrainz lists for them. */
  alias: boolean
}
export type ArtistNames = {
  /** The name somebody chose. Without one, the newest album's is shown. */
  choice: string | null
  /** The newest album: its tagged artist name, title and year. */
  latest: [string, string, number | null] | null
  options: NameOption[]
}
export type ArtistPageData = {
  names: ArtistNames
  artist: ArtistAbout
  prefs: Prefs
  overrides: Partial<Prefs>
  releases: Release[]
  /** How many releases not in the collection are listed, newest first. */
  limit: number
  /** How many more there are. */
  older: number
  page_size: number
  buy: Buy[]
}

export type Hits = {
  artists: { id: number; name: string; image_id: number | null }[]
  albums: {
    /** The album, where there are files; else the release. */
    id: number | null
    release_group_id: string | null
    title: string
    artist: string
    year: number | null
    cover_id: number | null
  }[]
  tracks: {
    album_id: number
    title: string
    album: string
    artist: string
    composer: string | null
    cover_id: number | null
  }[]
}
