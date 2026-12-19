import { useQuery } from '@tanstack/react-query'
import { Link, useParams, useRouterState } from '@tanstack/react-router'
import { Fragment, useEffect, useLayoutEffect, useRef, useState } from 'react'
import { Sleeve } from '../AlbumGrid'
import { AlbumView, TrackMover } from '../AlbumView'
import { api, type Album, type Match, type ReleaseDetail, type Upgrade } from '../api'
import { Loading, PageError, plural, useTitle } from '../ui'
import { CoverPicker } from '../covers'
import { History, MediaPicker, StatusPanel, UpgradeSwitch } from '../status'
import { AlbumMatch, facts, releaseLink } from './Match'

/** Editions with more tracks than yours, each with the tracks it adds. */
function Editions({ upgrades }: { upgrades: Upgrade[] }) {
  const [all, setAll] = useState(false)
  if (upgrades.length === 0) return <p className="quiet">No other edition adds tracks to yours.</p>
  const shown = all ? upgrades : upgrades.slice(0, 10)
  return (
    <div className="editions">
      <h4>Editions with more tracks</h4>
      <ul>
        {shown.map((u) => (
          <li key={u.release_id}>
            <a href={releaseLink(u.release_id)} target="_blank" rel="noreferrer">
              {facts(u) || u.title}
            </a>
            <small>
              {[`${plural(u.more, 'more track')} than yours`, u.disambiguation]
                .filter(Boolean)
                .join(', ')}
            </small>
            {u.tracks.length > 0 && (
              <details>
                <summary>What you’d get</summary>
                <ol className="added">
                  {u.tracks.map((track, i) => (
                    <li key={i}>
                      <span>
                        {track.title}
                        {track.note && <small> ({track.note})</small>}
                      </span>
                    </li>
                  ))}
                </ol>
              </details>
            )}
          </li>
        ))}
      </ul>
      {upgrades.length > shown.length && (
        <button type="button" onClick={() => setAll(true)}>
          Show {upgrades.length - shown.length} more
        </button>
      )}
    </div>
  )
}

/** Sets the title as large as fits the measure, like lettering on a sleeve. */
export function FittedTitle({ text }: { text: string }) {
  const ref = useRef<HTMLHeadingElement>(null)
  useLayoutEffect(() => {
    const el = ref.current!
    const fit = () => {
      let [low, high] = [24, 52]
      while (low < high) {
        const mid = Math.ceil((low + high) / 2)
        el.style.fontSize = `${mid}px`
        const fits = el.scrollWidth <= el.clientWidth && el.offsetHeight <= mid * 1.1 * 3 + 2
        if (fits) low = mid
        else high = mid - 1
      }
      el.style.fontSize = `${low}px`
    }
    fit()
    let width = el.clientWidth
    const observer = new ResizeObserver(() => {
      if (el.clientWidth !== width) {
        width = el.clientWidth
        fit()
      }
    })
    observer.observe(el)
    document.fonts.ready.then(fit)
    return () => observer.disconnect()
  }, [text])
  return (
    <h1 ref={ref} className="fitted">
      {text}
    </h1>
  )
}

/** What is not yet known about the release, with the way to settle it. */
function note(match?: Match) {
  if (!match) return null
  const text =
    match.state === 'matched' && !match.release_id && match.release_group_id
      ? ['Edition not known', 'Choose an edition']
      : match.state === 'rejected'
        ? ['Not on MusicBrainz', 'Match it']
        : match.state === 'review' || match.state === 'unmatched'
          ? ['Not matched', 'Match it']
          : null
  if (!text) return null
  const show = () => {
    const box = document.querySelector('.musicbrainz')
    for (let d = box?.closest('details'); d; d = d.parentElement?.closest('details')) d.open = true
    const change = box?.querySelector('details.change')
    if (change instanceof HTMLDetailsElement) change.open = true
    box?.scrollIntoView({ behavior: 'smooth', block: 'center' })
  }
  return (
    <>
      {text[0]}{' '}
      <button className="link" onClick={show}>
        {text[1]}
      </button>
    </>
  )
}

export function AlbumDetail() {
  const { id } = useParams({ from: '/albums/$id' })
  const query = useQuery({ queryKey: ['album', id], queryFn: () => api<Album>(`/albums/${id}`) })
  const group = query.data?.release_group_id
  useTitle(query.data?.title)
  // What MusicBrainz knows of it, shared with the actions below.
  const known = useQuery({
    queryKey: ['release', group],
    queryFn: () => api<ReleaseDetail>(`/releases/${group}`),
    enabled: !!group,
  })
  const match = useQuery({
    queryKey: ['match', Number(id)],
    queryFn: () => api<Match>(`/albums/${id}/match`),
    enabled: !!query.data && !query.data.missing,
  })
  // A link to #upgrades opens the album's upgrade settings, once there are some to open.
  const hash = useRouterState({ select: (s) => s.location.hash })
  const upgradable = !!known.data?.release && query.data?.missing === false
  useEffect(() => {
    const part = hash === 'upgrades' ? document.getElementById('upgrades') : null
    if (!part) return
    for (let d = part.closest('details'); d; d = d.parentElement?.closest('details') ?? null) d.open = true
    part.scrollIntoView({ behavior: 'smooth', block: 'center' })
  }, [hash, upgradable])
  if (query.error) return <PageError error={query.error} />
  const album = query.data
  if (!album) return <Loading />

  const release = known.data?.release
  const history = known.data?.history ?? []
  const upgrades = known.data?.upgrades ?? []

  return (
    <AlbumView
      coverId={album.cover_id}
      sleeve={<Sleeve album={album} />}
      heading={<FittedTitle text={album.title} />}
      artists={album.artists.map((artist, at) => (
        <Fragment key={artist.id}>
          {at > 0 && ', '}
          <Link to="/artists/$id" params={{ id: String(artist.id) }}>
            {artist.name}
          </Link>
        </Fragment>
      ))}
      albumArtist={album.artist}
      facts={{
        release,
        year: album.year,
        type: album.release_type,
        media: release ? <MediaPicker release={release} /> : <span>Digital</span>,
        tracks: album.tracks,
      }}
      notice={album.missing && <p className="notice">These files are no longer in your library.</p>}
      actions={
        group ? (
          <StatusPanel key={group} id={group} />
        ) : (
          <p className="quiet side-hint">
            Match this album to MusicBrainz, under Settings, to mark, wishlist or buy it.
          </p>
        )
      }
      noTracks="No files to list."
      unsettled={!group}
      releaseNote={note(match.data)}
      settings={
        (!album.missing || history.length > 0) && (
          <>
            {!album.missing && release && (
              <div className="box-part">
                <details className="part" id="upgrades">
                  <summary>Upgrades</summary>
                  <UpgradeSwitch release={release} />
                  {release.suggest && <Editions upgrades={upgrades} />}
                </details>
              </div>
            )}
            {!album.missing && (
              <>
                <div className="box-part">
                  <AlbumMatch key={album.id} album={album} known={release} />
                </div>
                {album.tracks.length > 0 && (
                  <div className="box-part">
                    <TrackMover key={album.id} albumId={album.id} tracks={album.tracks} />
                  </div>
                )}
                <div className="box-part">
                  <CoverPicker key={album.id} albumId={album.id} />
                </div>
              </>
            )}
            {history.length > 0 && (
              <div className="box-part">
                <History history={history} />
              </div>
            )}
          </>
        )
      }
    />
  )
}
