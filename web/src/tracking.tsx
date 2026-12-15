// A release is not tracked, or tracked and then listened to or not. Tracking is giving it a status.
import { type Release } from './api'
import { Glyph } from './icons'
import { useChange, useStatuses } from './releases'
import { ErrorNote } from './ui'

/** Albums in the collection always are. */
export const isTracked = (r: Release) => r.status_id !== null || r.album_id !== null

export const trackLabel = (r: Release) => {
  const kind = r.primary_type
  return `Track ${kind === 'EP' ? 'EP' : kind === 'Album' || kind === 'Single' ? kind.toLowerCase() : 'release'}`
}

export function useBuiltins() {
  const statuses = useStatuses()
  const id = (builtin: 'listened' | 'unlistened') =>
    statuses.data?.find((s) => s.builtin === builtin)?.id
  return { statuses: statuses.data, listened: id('listened'), unlistened: id('unlistened') }
}

/** The lines for tracking: one to start, then whether it has been listened to, and one to stop. */
export function Tracking({
  release,
  pending,
  onStatus,
  onStop,
}: {
  release: Release
  pending: boolean
  onStatus: (status: number) => void
  onStop: () => void
}) {
  const { statuses, listened, unlistened } = useBuiltins()
  const busy = pending || listened === undefined || unlistened === undefined
  if (!isTracked(release)) {
    return (
      <button className="side-row" disabled={busy} onClick={() => onStatus(unlistened!)}>
        <Glyph name="more" />
        <span className="side-name">{trackLabel(release)}</span>
      </button>
    )
  }
  const file = (status: number) => status !== release.status_id && onStatus(status)
  // A switch says it all until a person adds statuses of their own.
  const twoWay = statuses?.every((s) => s.builtin) ?? true
  return (
    <>
      {twoWay ? (
        <label className="side-row switch">
          <Glyph name="listen" />
          <span className="side-name">Listened</span>
          <input
            type="checkbox"
            role="switch"
            checked={release.status_id !== null && release.status_id === listened}
            disabled={busy}
            onChange={(e) => file(e.target.checked ? listened! : unlistened!)}
          />
        </label>
      ) : (
        <label className="side-row">
          <Glyph name="listen" />
          <span className="side-name">Status</span>
          <select
            value={release.status_id ?? ''}
            disabled={busy}
            onChange={(e) => file(Number(e.target.value))}
          >
            {statuses?.map((s) => (
              <option key={s.id} value={s.id}>
                {s.name}
              </option>
            ))}
          </select>
        </label>
      )}
      {release.album_id === null && !release.held && (
        <>
          {release.status_id === unlistened && (
            <p className="side-hint">On your New page until you’ve listened to it.</p>
          )}
          <button className="side-row" disabled={pending} onClick={onStop}>
            <Glyph name="stop" />
            <span className="side-name">Stop tracking</span>
          </button>
        </>
      )}
    </>
  )
}

/** On the corner of a cover, until it is tracked: the way to start. */
export function CoverTrack({ release }: { release: Release }) {
  const { unlistened } = useBuiltins()
  const change = useChange()
  if (unlistened === undefined || isTracked(release)) return null
  const label = trackLabel(release)
  return (
    <div className="on-cover">
      <button
        className="cover-track"
        aria-label={`${label}: ${release.title}`}
        title={label}
        disabled={change.isPending}
        onClick={() => change.mutate({ id: release.id, status_id: unlistened })}
      >
        <Glyph name="more" />
      </button>
      <ErrorNote error={change.error} />
    </div>
  )
}
