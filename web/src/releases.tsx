import { useMutation, useQuery, useQueryClient } from '@tanstack/react-query'
import { Link } from '@tanstack/react-router'
import { Sleeve } from './AlbumGrid'
import { api, type Held, type Release, type Status } from './api'
import { foldedRange } from './fold'
import type { Source } from './source'

export const useStatuses = () =>
  useQuery({ queryKey: ['statuses'], queryFn: () => api<Status[]>('/statuses') })

/** Look again while covers are on their way. */
export const whileCoversPend = (list: Release[] | undefined) =>
  list?.some((r) => r.cover_pending) ? 4000 : false

export type Change = {
  id: string
  status_id?: number
  /** False to stop tracking. */
  tracked?: false
  wishlisted?: boolean
  set_aside?: boolean
  note?: string
  held?: Held | ''
  upgrades?: boolean
}

export function useChange() {
  const client = useQueryClient()
  return useMutation({
    mutationFn: ({ id, ...body }: Change) => api(`/releases/${id}/state`, 'POST', body),
    onSuccess: () => {
      for (const key of ['new', 'wishlist', 'release', 'artist', 'artists', 'upgradable', 'albums']) {
        client.invalidateQueries({ queryKey: [key] })
      }
    },
  })
}

const monthNames = new Intl.DateTimeFormat(undefined, { month: 'long', timeZone: 'UTC' })

/** MusicBrainz dates may be only a year, or a year and month. */
/** When something happened, as ISO 8601 writes it, in the reader's own time zone. */
export function timestamp(at: string) {
  const d = new Date(at)
  const two = (n: number) => String(n).padStart(2, '0')
  const date = `${d.getFullYear()}-${two(d.getMonth() + 1)}-${two(d.getDate())}`
  return `${date} ${two(d.getHours())}:${two(d.getMinutes())}`
}

export function releaseDate(date: string | null) {
  if (!date) return 'Date unknown'
  const [year, month, day] = date.split('-').map(Number)
  if (!month) return String(year)
  const name = monthNames.format(Date.UTC(year, month - 1, 1))
  return day ? `${day} ${name} ${year}` : `${name} ${year}`
}

export const releaseKind = (r: Release) =>
  [r.primary_type, ...r.secondary_types].filter(Boolean).join(', ')

/** What a release is to you, as a small tag on its cover. Listened and owned ones need none. */
export type Marker = 'unlistened' | 'wishlisted' | 'set-aside'

const markers: Record<Marker, [label: string, path: string]> = {
  unlistened: ['Unlistened', 'M8 2.8a5.2 5.2 0 1 0 0 10.4A5.2 5.2 0 0 0 8 2.8z'],
  wishlisted: ['Wishlisted', 'M4.5 2.5h7v11L8 10.8 4.5 13.5z'],
  'set-aside': ['Set aside', 'M8 2.5a5.5 5.5 0 1 0 0 11 5.5 5.5 0 0 0 0-11zM4.2 11.8l7.6-7.6'],
}

export function ReleaseCard({
  release,
  source,
  mark,
  marker,
  children,
}: {
  release: Release
  /** The list it is shown in, for stepping through from its page. */
  source: Source
  /** Words to pick out in the title, when it was found by them. */
  mark?: string
  /** Tags the cover with what it is to you. */
  marker?: Marker
  children: React.ReactNode
}) {
  const range = mark ? foldedRange(release.title, mark) : null
  return (
    <Link to="/releases/$id" params={{ id: release.id }} state={{ crate: source }} className="card">
      {marker ? (
        <span className={`shelved marked-${marker}`}>
          <Sleeve album={release} />
          <span className={`cover-mark cover-mark-${marker}`}>
            <svg viewBox="0 0 16 16" aria-hidden="true">
              <path d={markers[marker][1]} />
            </svg>
            {markers[marker][0]}
          </span>
        </span>
      ) : (
        <Sleeve album={release} />
      )}
      <span className="card-title" title={release.title}>
        {range ? (
          <>
            {release.title.slice(0, range[0])}
            <mark>{release.title.slice(range[0], range[1])}</mark>
            {release.title.slice(range[1])}
          </>
        ) : (
          release.title
        )}
      </span>
      {children}
    </Link>
  )
}

export const heldNames: Record<Held, string> = {
  digital: 'Digital',
  vinyl: 'On vinyl',
  cd: 'On CD',
  cassette: 'On cassette',
  other: 'Owned otherwise',
}
