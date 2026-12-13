import { useQuery } from '@tanstack/react-query'
import { useState, type FormEvent } from 'react'
import { api, type Held, type Release, type ReleaseDetail, type Upgrade } from './api'
import { Glyph } from './icons'
import { ListenedDialog } from './ListenedDialog'
import { releaseDate, timestamp, useChange, useStatuses } from './releases'
import { ErrorNote, plural } from './ui'

/** Choices for a release with files in a library, and for one without. */
const ownedToo = [
  ['', 'Digital'],
  ['vinyl', 'Digital and vinyl'],
  ['cd', 'Digital and CD'],
  ['cassette', 'Digital and cassette'],
  ['other', 'Digital and something else'],
]
const notInLibrary = [
  ['', 'Not owned'],
  ['digital', 'Digital'],
  ['vinyl', 'Vinyl'],
  ['cd', 'CD'],
  ['cassette', 'Cassette'],
  ['other', 'Owned otherwise'],
]

/** What was recorded about a release before, newest first. */
export function History({ history }: { history: ReleaseDetail['history'] }) {
  return (
    <details>
      <summary>History ({history.length})</summary>
      <ol className="history">
        {history.map((h, i) => (
          <li key={i}>
            <time className="quiet num" dateTime={h.at}>
              {timestamp(h.at)}
            </time>
            <span>
              {h.what}
              {h.note && <q>{h.note}</q>}
            </span>
          </li>
        ))}
      </ol>
    </details>
  )
}

/** The form an album is owned in. Digital goes without saying where there are files. */
export function MediaPicker({ release }: { release: Release }) {
  const change = useChange()
  const owned = release.album_id !== null
  return (
    <>
      <select
        aria-label="Media"
        value={owned && release.held === 'digital' ? '' : (release.held ?? '')}
        disabled={change.isPending}
        onChange={(e) => change.mutate({ id: release.id, held: e.target.value as Held | '' })}
      >
        {(owned ? ownedToo : notInLibrary).map(([value, name]) => (
          <option key={value} value={value}>
            {name}
          </option>
        ))}
      </select>
      <ErrorNote error={change.error} />
    </>
  )
}

export function UpgradeSwitch({ release }: { release: Release }) {
  const change = useChange()
  return (
    <>
      <label className="switch">
        <input
          type="checkbox"
          role="switch"
          checked={release.suggest}
          disabled={change.isPending}
          onChange={(e) => change.mutate({ id: release.id, upgrades: e.target.checked })}
        />
        Look for editions with more tracks
      </label>
      <ErrorNote error={change.error} />
    </>
  )
}

/** Status, wishlist and notes, for one release group. */
export function StatusPanel({ id }: { id: string }) {
  const query = useQuery({
    queryKey: ['release', id],
    queryFn: () => api<ReleaseDetail>(`/releases/${id}`),
  })
  const statuses = useStatuses()
  const change = useChange()
  const [note, setNote] = useState('')
  const [noting, setNoting] = useState(false)
  const [hearing, setHearing] = useState(false)
  if (query.error) return <ErrorNote error={query.error} />
  if (!query.data) return null
  const { release } = query.data
  const listened = statuses.data?.find((s) => s.builtin === 'listened')?.id
  const unlistened = statuses.data?.find((s) => s.builtin === 'unlistened')?.id
  // A switch says it all until a person adds statuses of their own.
  const twoWay = statuses.data?.every((s) => s.builtin) ?? true

  // A note typed before choosing is recorded with the choice.
  const choose = (patch: { status_id?: number; wishlisted?: boolean }) =>
    change.mutate({ id, ...patch, note }, { onSuccess: () => setNote('') })
  const file = (status: number) => {
    if (status === release.status_id) return
    if (status === listened) setHearing(true)
    else choose({ status_id: status })
  }
  const save = (e: FormEvent) => {
    e.preventDefault()
    change.mutate(
      { id, note },
      {
        onSuccess: () => {
          setNote('')
          setNoting(false)
        },
      },
    )
  }

  return (
    <ul aria-label="Your copy">
      {twoWay ? (
        <li>
          <label className="side-row switch">
            <Glyph name="listen" />
            <span className="side-name">Listened</span>
            <input
              type="checkbox"
              role="switch"
              checked={release.status_id !== null && release.status_id === listened}
              disabled={change.isPending || listened === undefined || unlistened === undefined}
              onChange={(e) => file(e.target.checked ? listened! : unlistened!)}
            />
          </label>
        </li>
      ) : (
        <li>
          <label className="side-row">
            <Glyph name="listen" />
            <span className="side-name">Status</span>
            <select
              value={release.status_id ?? ''}
              disabled={change.isPending}
              onChange={(e) => file(Number(e.target.value))}
            >
              {release.status_id === null && <option value="">Not set</option>}
              {statuses.data?.map((s) => (
                <option key={s.id} value={s.id}>
                  {s.name}
                </option>
              ))}
            </select>
          </label>
        </li>
      )}
      {/* A switch that is already off cannot queue something that has no status yet. */}
      {twoWay && release.status_id === null && unlistened !== undefined && (
        <li>
          <button className="side-row" disabled={change.isPending} onClick={() => file(unlistened)}>
            <span className="glyph" />
            <span className="side-name">Mark as unlistened</span>
          </button>
        </li>
      )}
      <li>
        <button
          className={release.wishlisted ? 'side-row wished' : 'side-row'}
          disabled={change.isPending}
          onClick={() => choose({ wishlisted: !release.wishlisted })}
        >
          <Glyph name="wish" />
          <span className="side-name">
            {release.wishlisted ? 'Remove from wishlist' : 'Add to wishlist'}
          </span>
        </button>
      </li>
      <li>
        <button className="side-row" aria-expanded={noting} onClick={() => setNoting(!noting)}>
          <Glyph name="note" />
          <span className="side-name">Add a note</span>
        </button>
        {noting && (
          <form className="side-note" onSubmit={save}>
            <input
              aria-label="Note"
              value={note}
              onChange={(e) => setNote(e.target.value)}
              maxLength={2000}
              autoFocus
            />
            <button className="primary" disabled={!note.trim() || change.isPending}>
              Save note
            </button>
          </form>
        )}
        <ErrorNote error={change.error} />
      </li>
      {hearing && listened !== undefined && (
        <ListenedDialog
          release={release}
          status={listened}
          draft={note}
          onDone={() => setNote('')}
          onClose={() => setHearing(false)}
        />
      )}
    </ul>
  )
}

/** Editions with music that nothing in the collection has. */
export function Upgrades({ upgrades }: { upgrades: Upgrade[] }) {
  return (
    <details className="upgrades">
      <summary>{plural(upgrades.length, 'edition')} with more tracks</summary>
      <ul className="releases">
        {upgrades.map((u) => (
          <li key={u.release_id}>
            <details>
              <summary>
                {[u.title, u.disambiguation].filter(Boolean).join(', ')}
                <small>
                  {[u.date && releaseDate(u.date), u.country, u.format].filter(Boolean).join(', ')}
                  {'. '}
                  {plural(u.tracks.length, 'recording')} you do not have
                </small>
              </summary>
              <ol className="extra-tracks">
                {u.tracks.map((t, i) => (
                  <li key={i}>{t}</li>
                ))}
              </ol>
            </details>
          </li>
        ))}
      </ul>
    </details>
  )
}
