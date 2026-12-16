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

export function ReleaseCard({
  release,
  source,
  mark,
  children,
}: {
  release: Release
  /** The list it is shown in, for stepping through from its page. */
  source: Source
  /** Words to pick out in the title, when it was found by them. */
  mark?: string
  children: React.ReactNode
}) {
  const range = mark ? foldedRange(release.title, mark) : null
  return (
    <Link to="/releases/$id" params={{ id: release.id }} state={{ crate: source }} className="card">
      <Sleeve album={release} />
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
