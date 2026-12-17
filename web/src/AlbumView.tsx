import { useMutation, useQueryClient } from '@tanstack/react-query'
import { type ReactNode, useEffect, useRef, useState } from 'react'
import { api, type Release, type Track } from './api'
import { Artwork } from './Backdrop'
import { Glyph } from './icons'
import { releaseDate, releaseKind } from './releases'
import { lands, SiteRow } from './sites'
import { duration, ErrorNote, plural } from './ui'

type Facts = {
  /** What MusicBrainz knows. Absent for an album not matched to it. */
  release?: Release
  year?: number | null
  type?: string | null
  /** The control for the form it is owned in. */
  media: ReactNode
  tracks: Track[]
}

/** The page for an album, whether or not it is in the collection. */
export function AlbumView({
  coverId,
  sleeve,
  heading,
  artists,
  facts,
  actions,
  notice,
  noTracks,
  albumArtist,
  settings,
  unsettled,
  releaseNote,
}: {
  coverId: number | null
  sleeve: ReactNode
  heading: ReactNode
  artists: ReactNode
  facts: Facts
  actions: ReactNode
  notice?: ReactNode
  /** Why there is no track list, when there is none. */
  noTracks?: string
  albumArtist: string
  /** How this album is looked after: its match, its cover, what to check for and its history. */
  settings?: ReactNode
  /** Something under Settings wants attention, so it starts open. */
  unsettled?: boolean
  /** Said under the media, when the release is not settled. */
  releaseNote?: ReactNode
}) {
  const { release, year, type, media, tracks: files } = facts
  const tracks = files.filter((t) => !t.extra)
  const extras = files.filter((t) => t.extra)
  const date = release?.date ? releaseDate(release.date) : year ? String(year) : 'Date unknown'
  // Opened when something wants attention, and never shut again from here: a match made
  // under it would otherwise close the box on the person making it.
  const box = useRef<HTMLDetailsElement>(null)
  useEffect(() => {
    if (unsettled && box.current) box.current.open = true
  }, [unsettled])

  return (
    <article className="album">
      <Artwork coverId={coverId} />
      <div className="album-aside">
        {sleeve}
        <div className="box side">
          <ul aria-label="About this release">
            <li className="side-row">
              <Glyph name="date" />
              <span className="side-name">
                <span className="visually-hidden">Released </span>
                {release?.upcoming ? `${date} (not out yet)` : date}
              </span>
            </li>
            <li className="side-row">
              <Glyph name="disc" />
              <span className="side-name">
                {(release && releaseKind(release)) || type || 'Unknown type'}
                {tracks.length > 0 && `, ${plural(tracks.length, 'track')}`}
              </span>
            </li>
            <li className="side-row">
              <Glyph name="media" />
              <span className="side-name">Media</span>
              {media}
            </li>
            {releaseNote && (
              <li className="side-row">
                <Glyph name="disc" />
                <span className="side-name">{releaseNote}</span>
              </li>
            )}
          </ul>
          {actions}
          {release && (
            <ul aria-label="Elsewhere">
              {release.buy?.map((b) => (
                <SiteRow key={b.store} site={b.store} href={b.url}>
                  {b.store}
                  {lands[b.to]}
                </SiteRow>
              ))}
              <SiteRow
                site="MusicBrainz"
                icon="disc"
                href={`https://musicbrainz.org/release-group/${release.id}`}
              >
                MusicBrainz
              </SiteRow>
            </ul>
          )}
        </div>
      </div>

      <div className="album-main">
        <header className="album-title">
          {heading}
          <p className="field-artist">{artists}</p>
        </header>
        {notice}
        <section className="box album-tracks" aria-labelledby="tracks-title">
          <h2 id="tracks-title">Tracks</h2>
          {tracks.length > 0 ? (
            <TrackList tracks={tracks} albumArtist={albumArtist} />
          ) : (
            <p className="quiet">{noTracks}</p>
          )}
        </section>
        {extras.length > 0 && (
          <section className="box album-tracks" aria-labelledby="extras-title">
            <h2 id="extras-title">Extras</h2>
            <p className="quiet extras-about">
              Extras aren’t on the official track list, such as additional tracks and videos.
            </p>
            <div className="tracks">
              <ol>
                {extras.map((t) => (
                  <Row
                    key={t.id}
                    track={t}
                    lead={<FileKind video={t.video} />}
                    albumArtist={albumArtist}
                  />
                ))}
              </ol>
            </div>
          </section>
        )}
        {settings && (
          <details className="box fold" ref={box}>
            <summary>Settings</summary>
            <div className="fold-body">{settings}</div>
          </details>
        )}
      </div>
    </article>
  )
}

function FileKind({ video }: { video?: boolean }) {
  return (
    <svg className="file-kind" viewBox="0 0 18 18" role="img" aria-label={video ? 'Video' : 'Song'}>
      {video ? (
        <path d="M4 4h10a2 2 0 0 1 2 2v6a2 2 0 0 1-2 2H4a2 2 0 0 1-2-2V6a2 2 0 0 1 2-2zM5.5 4v10M12.5 4v10M2 9h3.5M12.5 9H16" />
      ) : (
        <path d="M7 13.5V4l8-1.5V12M7 13.5a2 2 0 1 1-4 0 2 2 0 0 1 4 0zM15 12a2 2 0 1 1-4 0 2 2 0 0 1 4 0z" />
      )}
    </svg>
  )
}

function Row({
  track: t,
  lead,
  albumArtist,
}: {
  track: Track
  lead: ReactNode
  albumArtist: string
}) {
  return (
    <li>
      <span className="num quiet">{lead}</span>
      <span className="track-title">
        {t.title ?? 'Untitled'}
        {t.artist && t.artist !== albumArtist && <small>{t.artist}</small>}
        {t.moved && <small className="quiet">Moved by you</small>}
      </span>
      {t.composer && (
        <small className="track-composer">
          <span>Composed by </span>
          {t.composer}
        </small>
      )}
      <span className="num quiet track-time">{duration(t.duration_ms)}</span>
    </li>
  )
}

function TrackList({ tracks, albumArtist }: { tracks: Track[]; albumArtist: string }) {
  const discs = new Map<number, Track[]>()
  for (const t of tracks) {
    const n = t.disc_no ?? 1
    discs.set(n, [...(discs.get(n) ?? []), t])
  }
  // One disc reads straight down. Several sit side by side, one to a column.
  const several = discs.size > 1
  const lists = [...discs].map(([disc, list]) => (
    <div key={disc} className="tracks">
      {several && <h3>Disc {disc}</h3>}
      <ol>
        {list.map((t, i) => (
          <Row key={t.id ?? i} track={t} lead={t.track_no ?? ''} albumArtist={albumArtist} />
        ))}
      </ol>
    </div>
  ))
  return <div className={several ? 'discs' : 'one-disc'}>{lists}</div>
}

/** Moves an album's files between its tracks and its extras. */
export function TrackMover({ albumId, tracks }: { albumId: number; tracks: Track[] }) {
  const client = useQueryClient()
  const move = useMutation({
    mutationFn: (t: Track) =>
      api(`/albums/${albumId}/files/${t.id}/extra`, 'POST', { extra: !t.extra }),
    onSuccess: () =>
      Promise.all(
        ['album', 'release', 'releases', 'upgradable', 'match'].map((key) =>
          client.invalidateQueries({ queryKey: [key] }),
        ),
      ),
  })
  // The title stays in view over a long list, and needs a backdrop only while it does.
  const fold = useRef<HTMLDetailsElement>(null)
  const [stuck, setStuck] = useState(false)
  useEffect(() => {
    const check = () => {
      const el = fold.current
      setStuck(!!el?.open && el.getBoundingClientRect().top < 0)
    }
    window.addEventListener('scroll', check, { passive: true })
    return () => window.removeEventListener('scroll', check)
  }, [])

  const group = (name: string, list: Track[], empty: string) => (
    <>
      <h4>
        {name} <span className="quiet num">{list.length}</span>
      </h4>
      {list.length === 0 ? (
        <p className="quiet none">{empty}</p>
      ) : (
        <ul>
          {list.map((t) => (
            <li key={t.id}>
              <span className="name">
                {t.title ?? 'Untitled'}
                {t.moved && <small>Moved by you</small>}
              </span>
              <span className="num quiet">{duration(t.duration_ms)}</span>
              <button disabled={move.isPending} onClick={() => move.mutate(t)}>
                {t.extra ? 'Move to Tracks' : 'Move to Extras'}
              </button>
            </li>
          ))}
        </ul>
      )}
    </>
  )
  return (
    <details className="mover" ref={fold}>
      <summary className={stuck ? 'stuck' : undefined}>Tracks and extras</summary>
      <ErrorNote error={move.error} />
      {group('Tracks', tracks.filter((t) => !t.extra), 'No tracks.')}
      {group('Extras', tracks.filter((t) => t.extra), 'None yet.')}
    </details>
  )
}
