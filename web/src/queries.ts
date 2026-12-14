import { useQuery, useQueryClient } from '@tanstack/react-query'
import { useEffect, useRef } from 'react'
import { api, type Library, type Matching, type Session } from './api'

export const useSession = () =>
  useQuery({ queryKey: ['session'], queryFn: () => api<Session>('/session'), staleTime: Infinity })

export const isScanning = (l: Library) =>
  l.scan?.status === 'queued' || l.scan?.status === 'running'

/** Libraries, polled while a scan is under way. */
export function useLibraries() {
  const client = useQueryClient()
  const query = useQuery({
    queryKey: ['libraries'],
    queryFn: () => api<Library[]>('/libraries'),
    // Now and then when idle, to notice a scheduled scan.
    refetchInterval: (q) => (q.state.data?.some(isScanning) ? 1500 : 60_000),
  })
  const scanning = query.data?.some(isScanning) ?? false
  const wasScanning = useRef(false)
  useEffect(() => {
    // A finished scan may have changed anything in the collection.
    if (wasScanning.current && !scanning) {
      for (const key of ['matching', 'albums', 'album', 'artists', 'artist', 'issues', 'new', 'wishlist', 'release']) {
        client.invalidateQueries({ queryKey: [key] })
      }
    }
    wasScanning.current = scanning
  }, [scanning, client])
  return query
}

/** Matching progress, polled while albums are waiting. */
export function useMatching() {
  const client = useQueryClient()
  const query = useQuery({
    queryKey: ['matching'],
    queryFn: () => api<Matching>('/matching'),
    refetchInterval: (q) => (q.state.data?.enabled && q.state.data.pending > 0 ? 4000 : 60_000),
  })
  const settled = query.data
    ? query.data.matched + query.data.review + query.data.unmatched
    : undefined
  const before = useRef(settled)
  useEffect(() => {
    // Newly matched albums may have gained covers.
    if (before.current !== undefined && settled !== before.current) {
      for (const key of ['albums', 'unsettled']) client.invalidateQueries({ queryKey: [key] })
    }
    before.current = settled
  }, [settled, client])
  return query
}
