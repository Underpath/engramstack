import { useMutation, useQueryClient } from '@tanstack/react-query'
import { type ReactNode, useState } from 'react'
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
  albumId,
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
  /** The album in the collection, whose songs can be moved to and from its extras. */
  albumId?: number
}) {
  const { release, year, type, media, tracks: files } = facts
  const tracks = files.filter((t) => !t.extra)
  const extras = files.filter((t) => t.extra)
  const [sorting, setSorting] = useState(false)
  const client = useQueryClient()
  const move = useMutation({
    mutationFn: (t: Track) =>
      api(`/albums/${albumId}/files/${t.id}/extra`, 'POST', { extra: !t.extra }),
    onSuccess: () =>
      Promise.all(
        ['album', 'release', 'releases', 'upgrades', 'match'].map((key) =>
          client.invalidateQueries({ queryKey: [key] }),
        ),
      ),
  })
  const mover = sorting && albumId ? (t: Track) => move.mutate(t) : undefined
  const date = release?.date ? releaseDate(release.date) : year ? String(year) : 'Date unknown'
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
          <div className="tracks-head">
            <h2 id="tracks-title">Tracks</h2>
            {albumId && files.length > 0 && (
              <button onClick={() => setSorting(!sorting)} aria-pressed={sorting}>
                {sorting ? 'Done' : 'Move songs'}
              </button>
            )}
          </div>
          <ErrorNote error={move.error} />
          {tracks.length > 0 ? (
            <TrackList tracks={tracks} albumArtist={albumArtist} onMove={mover} />
          ) : (
            <p className="quiet">{noTracks}</p>
          )}
        </section>
        {extras.length > 0 && (
          <section className="box album-tracks" aria-labelledby="extras-title">
            <h2 id="extras-title">Extras</h2>
            <p className="quiet extras-about">
              Files you have that aren’t part of this release. They aren’t counted as tracks.
            </p>
            <div className="tracks">
              <ol>
                {extras.map((t) => (
                  <Row
                    key={t.id}
                    track={t}
                    lead={<FileKind video={t.video} />}
                    albumArtist={albumArtist}
                    onMove={mover}
                  />
                ))}
              </ol>
            </div>
          </section>
        )}
        {settings && (
          <details className="box fold" open={unsettled}>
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
  onMove,
}: {
  track: Track
  lead: ReactNode
  albumArtist: string
  onMove?: (t: Track) => void
}) {
  return (
    <li className={onMove ? 'moving' : undefined}>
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
      {onMove && (
        <button className="mover" onClick={() => onMove(t)}>
          {t.extra ? 'Move to Tracks' : 'Move to Extras'}
        </button>
      )}
    </li>
  )
}

function TrackList({
  tracks,
  albumArtist,
  onMove,
}: {
  tracks: Track[]
  albumArtist: string
  onMove?: (t: Track) => void
}) {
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
          <Row key={t.id ?? i} track={t} lead={t.track_no ?? ''} albumArtist={albumArtist} onMove={onMove} />
        ))}
      </ol>
    </div>
  ))
  return <div className={several ? 'discs' : 'one-disc'}>{lists}</div>
}
