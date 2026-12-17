import { useMutation, useQuery, useQueryClient } from '@tanstack/react-query'
import { Link } from '@tanstack/react-router'
import { type ReactNode, useEffect, useRef, useState } from 'react'
import { Sleeve } from '../AlbumGrid'
import { api, type Candidate, type Match, type Release, type Track, type Unsettled } from '../api'
import { loosely } from '../fold'
import { useMatching } from '../queries'
import { releaseDate } from '../releases'
import { Empty, ErrorNote, Loading, plural, useTitle } from '../ui'

const releaseLink = (id: string) => `https://musicbrainz.org/release/${id}`

type Decision =
  | { action: 'use'; release: string }
  | { action: 'group'; release: string }
  | { action: 'retry' }
  | { action: 'reject' }

function useDecide(albumId: number, onDone?: () => void) {
  const client = useQueryClient()
  return useMutation({
    mutationFn: (decision: Decision) => api(`/albums/${albumId}/match`, 'POST', decision),
    onSuccess: () => {
      // Here and not at the call, which is forgotten if the menu has gone by then.
      onDone?.()
      return Promise.all(
        ['match', 'matching', 'unsettled', 'album'].map((key) =>
          client.invalidateQueries({ queryKey: [key] }),
        ),
      )
    },
  })
}

const regions = new Intl.DisplayNames(undefined, { type: 'region' })

/** Where an edition came out. XE and XW are MusicBrainz's own codes. */
const area = (code: string) =>
  code === 'XE'
    ? 'Europe'
    : code === 'XW'
      ? 'Worldwide'
      : /^[A-Z]{2}$/.test(code)
        ? regions.of(code)
        : code

/** What tells editions apart. */
const facts = (c: Pick<Candidate, 'date' | 'country' | 'format'>) =>
  [
    c.date && releaseDate(c.date),
    c.country && area(c.country),
    c.format === 'Digital Media' ? 'Digital' : c.format,
  ]
    .filter(Boolean)
    .join(', ')

const same = (a: string, b: string) => loosely(a, b) && loosely(b, a)

function Releases({
  album,
  releases,
  chosen,
  onUse,
  busy,
  have,
}: {
  album: { title: string; artist: string }
  /** How many songs the album has, to say what an edition with fewer would leave over. */
  have?: number
  releases: Candidate[]
  chosen?: string | null
  onUse: (id: string) => void
  busy: boolean
}) {
  return (
    <ul className="releases">
      {releases.map((r) => {
        // A row is named only where it could be taken for another album. Editions of this one
        // are told apart by their facts.
        const other =
          !same(r.title, album.title) || (!!r.artist && !same(r.artist, album.artist))
        const name = other ? [r.title, r.artist].filter(Boolean).join(' by ') : ''
        const told = facts(r)
        return (
          <li key={r.release_id}>
            <span>
              <strong>{name || told || r.title}</strong>
              <small>
                {[name && told, plural(r.tracks, 'track'), r.disambiguation]
                  .filter(Boolean)
                  .join(', ')}
              </small>
              {have !== undefined && r.tracks < have && (
                <small>
                  Your other {plural(have - r.tracks, 'file')} would go to Extras, if all its tracks
                  are there.
                </small>
              )}
            </span>
            <a href={releaseLink(r.release_id)} target="_blank" rel="noreferrer">
              MusicBrainz
            </a>
            {r.release_id === chosen ? (
              <span className="yours">Yours</span>
            ) : (
              <button type="button" onClick={() => onUse(r.release_id)} disabled={busy}>
                Use this
              </button>
            )}
          </li>
        )
      })}
    </ul>
  )
}

/** Searching for the right release, or pasting one. */
function Correct({
  album,
  onDone,
  children,
}: {
  album: { id: number; title: string; artist: string }
  onDone?: () => void
  /** The way back, which shares the row of the last button. */
  children?: ReactNode
}) {
  const decide = useDecide(album.id, onDone)
  const [terms, setTerms] = useState<{ title: string; artist: string }>()
  const search = useQuery({
    queryKey: ['match-search', album.id, terms],
    queryFn: () =>
      api<Candidate[]>(`/albums/${album.id}/match/search?${new URLSearchParams(terms)}`),
    enabled: !!terms,
  })
  const use = (release: string) => decide.mutate({ action: 'use', release })
  return (
    <div className="correct">
      <form
        className="inline-form"
        onSubmit={(e) => {
          e.preventDefault()
          const form = new FormData(e.currentTarget)
          setTerms({ title: String(form.get('title')), artist: String(form.get('artist')) })
        }}
      >
        <label>
          Title
          <input name="title" defaultValue={album.title} required />
        </label>
        <label>
          Artist
          <input name="artist" defaultValue={album.artist} />
        </label>
        <button className="primary">Search MusicBrainz</button>
      </form>
      {search.isFetching && <p className="quiet">Searching</p>}
      <ErrorNote error={search.error} />
      {search.data?.length === 0 && <p>Nothing found. Try fewer words.</p>}
      {search.data && (
        <Releases album={album} releases={search.data} onUse={use} busy={decide.isPending} />
      )}
      <form
        onSubmit={(e) => {
          e.preventDefault()
          use(String(new FormData(e.currentTarget).get('release')))
        }}
      >
        <label>
          Or paste a release link from musicbrainz.org
          <input name="release" required />
        </label>
        <div className="act">
          <button className="primary" disabled={decide.isPending}>
            Use this edition
          </button>
          {children}
        </div>
      </form>
      <ErrorNote error={decide.error} />
    </div>
  )
}

const Chevron = () => (
  <svg viewBox="0 0 18 18" aria-hidden="true">
    <path d="M7 4l5 5-5 5" />
  </svg>
)

type Step = 'choose' | 'confirm' | 'reject' | 'editions' | 'find' | 'retry'

/** What can be said about an album: which edition it is, which album, or that it is to be left
 * unmatched. Each choice opens its own step, and nothing is done until a button there is pressed. */
function Settle({
  album,
  editions,
  current,
  group,
  rejected,
  again,
  summary,
  heading,
  have,
  onDone,
}: {
  have?: number
  heading?: string
  album: { id: number; title: string; artist: string }
  /** The editions of the album, or the likeliest ones. */
  editions: Candidate[]
  /** The edition the album is matched to now, if any. */
  current?: string | null
  /** The album is matched to a release group, whichever edition it is. */
  group?: boolean
  /** The album has been left unmatched. */
  rejected?: boolean
  /** There is a match or a choice to forget. */
  again?: boolean
  summary?: string
  onDone?: () => void
}) {
  const [step, setStep] = useState<Step>('choose')
  const decide = useDecide(album.id, () => {
    setStep('choose')
    onDone?.()
  })
  const best = editions[0]
  const busy = decide.isPending
  const back = (
    <button type="button" onClick={() => setStep('choose')}>
      Back
    </button>
  )
  const foot = <div className="foot">{back}</div>
  const its = best && (
    <>
      It’s <b>{best.title}</b> by <b>{best.artist || album.artist}</b>.
    </>
  )

  const choice = (to: Step, title: string, text: ReactNode, chosen?: boolean) => (
    <li>
      <button type="button" className={chosen ? 'opt lead' : 'opt'} onClick={() => setStep(to)}>
        <strong>
          {title}
          {chosen && <span className="badge">Current</span>}
        </strong>
        <span className="d">{text}</span>
        <Chevron />
      </button>
    </li>
  )

  /** A step that asks before doing something. */
  const ask = (
    question: string,
    text: ReactNode,
    verb: string,
    decision: Decision,
    done?: boolean,
  ) => (
    <div className="steps">
      <p>
        <strong>{question}</strong>
      </p>
      <p>{text}</p>
      <ErrorNote error={decide.error} />
      {done ? (
        <>
          <p className="quiet">This is your current choice.</p>
          {foot}
        </>
      ) : (
        <div className="act">
          <button
            type="button"
            className="primary"
            disabled={busy}
            onClick={() => decide.mutate(decision)}
          >
            {verb}
          </button>
          {back}
        </div>
      )}
    </div>
  )

  return (
    <div className="settle">
      {step === 'choose' && (
        <>
          {heading && <h4>{heading}</h4>}
          {summary && <p className="quiet">{summary}</p>}
          <ul className="opts">
            {editions.length > 0 &&
              choice(
                'editions',
                'It’s one of the editions in MusicBrainz',
                'Choose a MusicBrainz release that matches.',
                !!current,
              )}
            {best &&
              choice(
                'confirm',
                'It’s this album, but the edition is not in MusicBrainz',
                <>{its} The artist is linked to MusicBrainz, and no edition is recorded.</>,
                group,
              )}
            {choice(
              'reject',
              'Leave unmatched',
              'It stays in your collection, using your files’ tags.',
              rejected,
            )}
            {choice('find', 'It’s a different album', 'Search MusicBrainz, or paste a release link.')}
            {again &&
              choice(
                'retry',
                'Match again from the files',
                'Forgets your choice and reads your files’ tags again.',
              )}
          </ul>
        </>
      )}
      {step === 'editions' && (
        <div className="steps">
          <h4>Which edition is yours?</h4>
          <Releases
            album={album}
            releases={editions}
            have={have}
            chosen={current}
            onUse={(release) => decide.mutate({ action: 'use', release })}
            busy={busy}
          />
          <ErrorNote error={decide.error} />
          {foot}
        </div>
      )}
      {step === 'confirm' &&
        best &&
        ask(
          'Use this album without an edition?',
          <>{its} Upgrades will compare your files with every edition.</>,
          'Use this album',
          { action: 'group', release: best.release_id },
          group,
        )}
      {step === 'reject' &&
        ask(
          'Leave this album unmatched?',
          'This removes the MusicBrainz links and any cover taken from there.',
          'Leave unmatched',
          { action: 'reject' },
          rejected,
        )}
      {step === 'retry' &&
        ask(
          'Match again from the files?',
          'Forgets your choice and reads your files’ tags again.',
          'Match again',
          { action: 'retry' },
        )}
      {step === 'find' && (
        <div className="steps">
          <h4>Find the album</h4>
          <Correct album={album} onDone={onDone}>
            {back}
          </Correct>
        </div>
      )}
    </div>
  )
}

const matchedHow = {
  tags: 'Matched from your files’ tags.',
  search: 'Matched by search.',
  manual: 'Chosen by you.',
}

const editionRange = (editions: Candidate[]) => {
  const sizes = editions.map((e) => e.tracks)
  const [low, high] = [Math.min(...sizes), Math.max(...sizes)]
  return low === high ? `${plural(low, 'track')}` : `between ${low} and ${high} tracks`
}

/** What the album is now, in a heading and a line under it. */
function standing(match: Match, title: string): [string, string] {
  if (match.state === 'matched') {
    if (!match.release_id && match.release_group_id) {
      return ['Edition not in MusicBrainz', 'Upgrades compare your files with every edition.']
    }
    const edition = match.editions.find((e) => e.release_id === match.release_id)
    return [(edition && facts(edition)) || title, matchedHow[match.source ?? 'search']]
  }
  if (match.state === 'rejected') return ['Left unmatched', 'Showing what is in your files’ tags.']
  if (match.state === 'review') {
    return ['Which album is it?', 'It isn’t an exact match for any edition on MusicBrainz.']
  }
  if (match.state === 'unmatched') return ['Which album is it?', 'Nothing suitable was found.']
  return match.enabled
    ? ['Checking MusicBrainz', 'This can take a few seconds.']
    : ['Waiting to be matched', 'Matching is off.']
}

/** Which release an album is, how that was decided, and the means to change it. */
export function AlbumMatch({
  album,
  known,
}: {
  album: { id: number; title: string; artist: string; tracks: Track[] }
  /** What MusicBrainz knows of the album it is matched to. */
  known?: Release
}) {
  const [changing, setChanging] = useState(false)
  const [saved, setSaved] = useState(false)
  const client = useQueryClient()
  const query = useQuery({
    queryKey: ['match', album.id],
    queryFn: () => api<Match>(`/albums/${album.id}/match`),
    refetchInterval: (q) =>
      q.state.data?.enabled && q.state.data.state === 'pending' ? 1500 : false,
  })
  const state = query.data?.state
  const previous = useRef(state)
  useEffect(() => {
    // A finished match can change the cover, composers and release type.
    if (previous.current === 'pending' && state && state !== 'pending') {
      client.invalidateQueries({ queryKey: ['album', String(album.id)] })
    }
    previous.current = state
  }, [state, album.id, client])

  // Opens by itself while there is something to settle.
  const fold = useRef<HTMLDetailsElement>(null)
  const unsettled = state === 'review' || state === 'unmatched'
  useEffect(() => {
    if (unsettled && fold.current) fold.current.open = true
  }, [unsettled])

  const match = query.data
  if (!match) return <ErrorNote error={query.error} />
  const matched = match.state === 'matched'
  const [name, line] = standing(match, known?.title ?? album.title)
  // Only an edition is linked. The album's own link is under the cover.
  const link = matched && match.release_id ? releaseLink(match.release_id) : null
  const settle = (
    <Settle
      album={album}
      // The current edition first.
      editions={(matched ? match.editions : match.candidates)
        .map((e) => ({ artist: '', ...e }))
        .sort(
          (a, b) =>
            Number(b.release_id === match.release_id) - Number(a.release_id === match.release_id),
        )}
      current={match.release_id}
      group={matched && !match.release_id && !!match.release_group_id}
      rejected={match.state === 'rejected'}
      again={!unsettled}
      have={album.tracks.filter((t) => !t.video).length}
      onDone={() => {
        setSaved(true)
        setChanging(false)
      }}
    />
  )
  return (
    <details
      className="part musicbrainz"
      ref={fold}
      onToggle={(e) => {
        if (e.target === e.currentTarget && !e.currentTarget.open) setChanging(false)
      }}
    >
      <summary>Edition</summary>
      <div className="now" role="status">
        <strong>{name}</strong>
        <span className="quiet">
          {saved && !match.note && match.state !== 'pending' && 'Saved. '}
          {line}
        </span>
        {link && (
          <a href={link} target="_blank" rel="noreferrer">
            View on MusicBrainz
          </a>
        )}
      </div>
      {match.note && <p className="notice">{match.note}</p>}
      {unsettled ? (
        <div className="panel">{settle}</div>
      ) : (
        <details
          className="change"
          open={changing}
          onToggle={(e) => setChanging(e.currentTarget.open)}
        >
          <summary>Change</summary>
          {/* Made afresh each time, so it always opens on the choices. */}
          {changing && <div className="panel">{settle}</div>}
        </details>
      )}
    </details>
  )
}

function UnsettledAlbum({ album, rejected }: { album: Unsettled; rejected: boolean }) {
  const [searching, setSearching] = useState(false)
  const decide = useDecide(album.id)
  return (
    <li className="box unsettled">
      <Sleeve album={album} size={250} />
      <div>
        <h2>
          <Link to="/albums/$id" params={{ id: String(album.id) }}>
            {album.title}
          </Link>
        </h2>
        <p>{album.artist}</p>
        <p className="quiet">
          {plural(album.tracks, 'track')}
          {album.year && `, ${album.year}`}
          {album.folder && ` in ${album.folder}`}
        </p>
        {album.note && <p className="notice">{album.note}</p>}
        {rejected ? (
          <>
            <p>Marked as not being on MusicBrainz.</p>
            <ErrorNote error={decide.error} />
            {!searching && (
              <div className="actions">
                <button onClick={() => setSearching(true)}>Find it another way</button>
                <button
                  onClick={() => decide.mutate({ action: 'retry' })}
                  disabled={decide.isPending}
                >
                  Match again from the files
                </button>
              </div>
            )}
            {searching && (
              <div className="panel">
                <h4>Find the album</h4>
                <Correct album={album}>
                  <button type="button" onClick={() => setSearching(false)}>
                    Cancel
                  </button>
                </Correct>
              </div>
            )}
          </>
        ) : (
          <>
            <p className="why">
              {album.candidates.length > 0
                ? 'It isn’t an exact match for any edition on MusicBrainz.'
                : 'Nothing suitable was found.'}
            </p>
            <Settle
              album={album}
              have={album.tracks}
              editions={album.candidates}
              summary={
                album.candidates.length > 0
                  ? `Your ${plural(album.tracks, 'track')}${album.year ? `, ${album.year}` : ''}. The editions have ${editionRange(album.candidates)}.`
                  : undefined
              }
            />
          </>
        )}
      </div>
    </li>
  )
}

export function Review() {
  useTitle('Review')
  const [pages, setPages] = useState([0])
  const [skipped, setSkipped] = useState([0])
  const status = useMatching()
  const total = status.data ? status.data.review + status.data.unmatched : 0
  return (
    <div className="review">
      <header className="toolbar">
        <h1>Review</h1>
        {total > 0 && <p className="quiet">{plural(total, 'album')} to settle</p>}
      </header>
      {pages.map((after, i) => (
        <UnsettledPage
          key={after}
          after={after}
          last={i === pages.length - 1}
          more={(next) => setPages([...pages, next])}
        />
      ))}
      {status.data && status.data.rejected > 0 && (
        <section>
          <h2 className="divider">Marked as not on MusicBrainz</h2>
          <p className="quiet">
            Search for the album again, or let the app have another go from the files.
          </p>
          {skipped.map((after, i) => (
            <UnsettledPage
              key={after}
              rejected
              after={after}
              last={i === skipped.length - 1}
              more={(next) => setSkipped([...skipped, next])}
            />
          ))}
        </section>
      )}
    </div>
  )
}

function UnsettledPage({
  after,
  last,
  more,
  rejected = false,
}: {
  after: number
  last: boolean
  more: (after: number) => void
  rejected?: boolean
}) {
  const query = useQuery({
    queryKey: ['unsettled', rejected, after],
    queryFn: () => api<Unsettled[]>(`/matching/attention?after=${after}&rejected=${rejected}`),
  })
  if (query.error) return <ErrorNote error={query.error} />
  if (!query.data) return <Loading />
  if (query.data.length === 0 && after === 0) return rejected ? null : (
      <Empty title="Nothing to review">
        <p>Albums that MusicBrainz could not match with certainty show up here.</p>
      </Empty>
    )
  return (
    <>
      <ul className="unsettled-list">
        {query.data.map((a) => (
          <UnsettledAlbum key={a.id} album={a} rejected={rejected} />
        ))}
      </ul>
      {last && query.data.length === 20 && (
        <button onClick={() => more(query.data.at(-1)!.id)}>Show more</button>
      )}
    </>
  )
}
