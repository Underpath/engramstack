import { useMutation, useQuery, useQueryClient } from '@tanstack/react-query'
import { useState } from 'react'
import { api, cover } from './api'
import { Box, Field } from './rows'
import { ErrorNote } from './ui'

type Covers = {
  options: { image_id: number; label: string; width: number; height: number }[]
  chosen: number | null
  searching: boolean
  searched: boolean
  can_search: boolean
}

/** The covers found for one album, side by side. */
export function CoverPicker({ albumId }: { albumId: number }) {
  const client = useQueryClient()
  const [open, setOpen] = useState(false)
  const key = ['covers', albumId]
  const query = useQuery({
    queryKey: key,
    queryFn: () => api<Covers>(`/albums/${albumId}/covers`),
    enabled: open,
    refetchInterval: (q) => (q.state.data?.searching ? 2000 : false),
  })
  const find = useMutation({
    mutationFn: () => api(`/albums/${albumId}/covers`, 'POST'),
    onSuccess: () => client.invalidateQueries({ queryKey: key }),
  })
  const choose = useMutation({
    mutationFn: (image_id: number | null) =>
      api(`/albums/${albumId}/covers`, 'PUT', { image_id }),
    onSuccess: () => {
      for (const k of ['covers', 'album', 'albums']) client.invalidateQueries({ queryKey: [k] })
    },
  })
  const data = query.data
  return (
    <details className="covers" onToggle={(e) => setOpen(e.currentTarget.open)}>
      <summary>Choose a cover</summary>
      <ErrorNote error={query.error ?? find.error ?? choose.error} />
      {data && (
        <>
          {data.options.length === 0 && <p className="quiet">No cover yet.</p>}
          <ul className="shelf">
            {data.options.map((o) => (
              <li key={o.image_id}>
                <button
                  className="pick"
                  aria-pressed={data.chosen === o.image_id}
                  disabled={choose.isPending}
                  onClick={() => choose.mutate(o.image_id)}
                >
                  <img className="sleeve" src={cover(o.image_id, 250)} alt="" />
                  <span>{o.label || 'Another edition'}</span>
                  <small>
                    {o.width} × {o.height}
                  </small>
                </button>
              </li>
            ))}
          </ul>
          <div className="actions">
            {data.can_search && !data.searched && (
              <button disabled={data.searching || find.isPending} onClick={() => find.mutate()}>
                {data.searching ? 'Looking' : 'Look for covers from other editions'}
              </button>
            )}
            {data.chosen !== null && (
              <button disabled={choose.isPending} onClick={() => choose.mutate(null)}>
                Use my usual cover
              </button>
            )}
          </div>
        </>
      )}
    </details>
  )
}

const orders = {
  disk: 'The one in my files',
  online: 'The one from the Cover Art Archive',
  largest: 'Whichever is largest',
}

export function CoverOrder() {
  const client = useQueryClient()
  const query = useQuery({
    queryKey: ['cover-order'],
    queryFn: () => api<{ order: string }>('/covers/order'),
  })
  const save = useMutation({
    mutationFn: (order: string) => api('/covers/order', 'PUT', { order }),
    onSuccess: () => {
      for (const k of ['cover-order', 'albums', 'album']) {
        client.invalidateQueries({ queryKey: [k] })
      }
    },
  })
  return (
    <Box title="Covers">
      <ul>
        <Field icon="image" label="Show" hint="A cover chosen on an album’s page wins">
          <select
            value={query.data?.order ?? 'disk'}
            disabled={!query.data || save.isPending}
            onChange={(e) => save.mutate(e.target.value)}
          >
            {Object.entries(orders).map(([value, name]) => (
              <option key={value} value={value}>
                {name}
              </option>
            ))}
          </select>
        </Field>
      </ul>
      <ErrorNote error={query.error ?? save.error} />
    </Box>
  )
}
