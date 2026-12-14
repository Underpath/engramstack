import { useQuery } from '@tanstack/react-query'
import { Link, Navigate, useParams, useRouterState } from '@tanstack/react-router'
import { Sleeve } from '../AlbumGrid'
import { AlbumView } from '../AlbumView'
import { api, type ReleaseDetail } from '../api'
import { whileCoversPend } from '../releases'
import { History, MediaPicker, StatusPanel } from '../status'
import { Loading, PageError, useTitle } from '../ui'
import { FittedTitle } from './Album'

export function ReleasePage() {
  const { id } = useParams({ from: '/releases/$id' })
  const crate = useRouterState({ select: (s) => s.location.state.crate })
  const query = useQuery({
    queryKey: ['release', id],
    queryFn: () => api<ReleaseDetail>(`/releases/${id}`),
    // The cover and the track list are fetched after the first look.
    refetchInterval: (q) =>
      q.state.data?.tracks_pending
        ? 4000
        : whileCoversPend(q.state.data && [q.state.data.release]),
  })
  useTitle(query.data?.release.title)
  if (query.error) return <PageError error={query.error} />
  if (!query.data) return <Loading />
  const { release, history, tracks, tracks_pending } = query.data
  // One in the collection has a single page, the album's own.
  if (release.album_id !== null) {
    return (
      <Navigate to="/albums/$id" params={{ id: String(release.album_id) }} state={{ crate }} replace />
    )
  }
  return (
    <AlbumView
      coverId={release.cover_id}
      sleeve={<Sleeve album={release} />}
      heading={<FittedTitle text={release.title} />}
      artists={
        release.artist_id === null ? (
          release.artist
        ) : (
          <Link to="/artists/$id" params={{ id: String(release.artist_id) }}>
            {release.artist}
          </Link>
        )
      }
      albumArtist={release.artist}
      facts={{ release, tracks, media: <MediaPicker release={release} /> }}
      actions={<StatusPanel id={release.id} />}
      settings={history.length > 0 && <History history={history} />}
      noTracks={
        tracks_pending
          ? 'Fetching the track list from MusicBrainz…'
          : 'MusicBrainz has no track list for this release.'
      }
    />
  )
}
