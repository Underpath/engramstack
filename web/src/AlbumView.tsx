import type { ReactNode } from 'react'
import { type Release, type Track } from './api'
import { Artwork } from './Backdrop'
import { Glyph } from './icons'
import { releaseDate, releaseKind } from './releases'
import { lands, SiteRow } from './sites'
import { duration, plural } from './ui'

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
  const { release, year, type, media, tracks } = facts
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
          <h2 id="tracks-title">Tracks</h2>
          {tracks.length > 0 ? (
            <TrackList tracks={tracks} albumArtist={albumArtist} />
          ) : (
            <p className="quiet">{noTracks}</p>
          )}
        </section>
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
          <li key={i}>
            <span className="num quiet">{t.track_no ?? ''}</span>
            <span className="track-title">
              {t.title ?? 'Untitled'}
              {t.artist && t.artist !== albumArtist && <small>{t.artist}</small>}
            </span>
            {t.composer && (
              <small className="track-composer">
                <span>Composed by </span>
                {t.composer}
              </small>
            )}
            <span className="num quiet track-time">{duration(t.duration_ms)}</span>
          </li>
        ))}
      </ol>
    </div>
  ))
  return <div className={several ? 'discs' : 'one-disc'}>{lists}</div>
}
