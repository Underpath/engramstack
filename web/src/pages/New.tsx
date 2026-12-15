import { useQuery } from '@tanstack/react-query'
import { Link } from '@tanstack/react-router'
import { useState } from 'react'
import { Sleeve } from '../AlbumGrid'
import { ReleaseMenu } from '../ReleaseMenu'
import { api, type NewReleases, type Release } from '../api'
import { ReleaseCard, releaseDate, whileCoversPend } from '../releases'
import { Empty, ErrorNote, Loading, useTitle } from '../ui'
import { fold } from '../fold'
import type { Source } from '../source'

/** Whole days from today, where MusicBrainz knows the day. */
function daysUntil(date: string | null) {
  const [year, month, day] = date?.split('-').map(Number) ?? []
  if (!day) return undefined
  const now = new Date()
  const today = Date.UTC(now.getFullYear(), now.getMonth(), now.getDate())
  return Math.max(0, Math.round((Date.UTC(year, month - 1, day) - today) / 86_400_000))
}

function Soon({ release, source }: { release: Release; source: Source }) {
  const days = daysUntil(release.date)
  return (
    <li>
      <Link
        to="/releases/$id"
        params={{ id: release.id }}
        state={{ crate: source }}
        className="box soon"
      >
        <Sleeve album={release} />
        <span>
          <strong>{release.title}</strong>
          <span>{release.artist}</span>
          <span className="quiet">{releaseDate(release.date)}</span>
        </span>
        {days !== undefined && (
          <span className="countdown">
            <strong className="num">{days}</strong>
            <span className="quiet">{days === 1 ? 'day to go' : 'days to go'}</span>
          </span>
        )}
      </Link>
    </li>
  )
}

export function New() {
  useTitle('New releases')
  const query = useQuery({
    queryKey: ['new'],
    queryFn: () => api<NewReleases>('/releases/new'),
    refetchInterval: (q) =>
      whileCoversPend(q.state.data && [...q.state.data.releases, ...q.state.data.upcoming]),
  })
  const data = query.data
  const [text, setText] = useState('')
  const needle = fold(text.trim())
  const matches = (r: Release) => fold(`${r.title} ${r.artist}`).includes(needle)
  const releases = data?.releases.filter(matches) ?? []
  const upcoming = data?.upcoming.filter(matches) ?? []
  const source = { list: 'new', text } as const

  return (
    <>
      <header className="toolbar">
        <h1>New releases</h1>
        {data && data.releases.length + data.upcoming.length > 8 && (
          <div className="tools">
            <input
              type="search"
              value={text}
              onChange={(e) => setText(e.target.value)}
              placeholder="Release or artist"
              aria-label="Filter releases"
            />
          </div>
        )}
      </header>
      <ErrorNote error={query.error} />
      {query.isPending && <Loading />}
      {upcoming.length > 0 && (
        <section className="coming-soon" aria-labelledby="coming">
          <h2 id="coming">Coming soon</h2>
          <ul>
            {upcoming.map((r) => (
              <Soon key={r.id} release={r} source={source} />
            ))}
          </ul>
        </section>
      )}
      {data && (
        <section aria-label="Out now">
          {upcoming.length > 0 && <h2 className="out-now">Out now</h2>}
          {data.releases.length === 0 && (
            <Empty title="Nothing waiting">
              <p>
                Releases from artists you follow appear here if they come out after you start
                following. To queue an older one, open it from <Link to="/artists">its artist</Link>{' '}
                and choose Track album.
              </p>
            </Empty>
          )}
          <ul className="shelf">
            {releases.map((r) => (
              <li key={r.id}>
                <div className="held-card">
                  <ReleaseCard release={r} source={source}>
                    <span className="card-sub">{r.artist}</span>
                    <span className="card-sub">{releaseDate(r.date)}</span>
                  </ReleaseCard>
                  {/* Sits on the corner of the cover, outside the link so each can be pressed. */}
                  <div className="on-cover">
                    <ReleaseMenu release={r} />
                  </div>
                </div>
              </li>
            ))}
          </ul>
        </section>
      )}
    </>
  )
}
