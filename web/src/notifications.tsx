import { useMutation, useQuery, useQueryClient } from '@tanstack/react-query'
import { useState, type FormEvent } from 'react'
import { api } from './api'
import { Action, Box, Field, Row } from './rows'
import { ErrorNote } from './ui'

type Kind = 'ntfy' | 'discord' | 'webhook'
type Channel = {
  id: number
  kind: Kind
  host: string
  last_sent_at: string | null
  last_error: string | null
}
type Overview = { feed: string | null; channels: Channel[] }

const names: Record<Kind, string> = { ntfy: 'ntfy', discord: 'Discord', webhook: 'Webhook' }
const addresses: Record<Kind, [string, string]> = {
  ntfy: ['Topic address', 'https://ntfy.sh/your-topic'],
  discord: ['Channel webhook address', 'https://discord.com/api/webhooks/…'],
  webhook: ['Address to post to', 'http://'],
}

export function Notifications() {
  const client = useQueryClient()
  const query = useQuery({
    queryKey: ['notifications'],
    queryFn: () => api<Overview>('/notifications'),
    refetchInterval: 60_000,
  })
  const refresh = () => client.invalidateQueries({ queryKey: ['notifications'] })
  // Links in messages and the feed lead back to wherever this page was opened from.
  const base = window.location.origin

  const feed = useMutation({
    mutationFn: (on: boolean) =>
      on ? api('/notifications/feed', 'POST', { base }) : api('/notifications/feed', 'DELETE'),
    onSuccess: refresh,
  })
  const [kind, setKind] = useState<Kind>('ntfy')
  const [url, setUrl] = useState('')
  const [token, setToken] = useState('')
  const add = useMutation({
    mutationFn: () => api('/notifications/channels', 'POST', { kind, url, token, base }),
    onSuccess: () => {
      setUrl('')
      setToken('')
      refresh()
    },
  })
  const test = useMutation({
    mutationFn: (id: number) => api(`/notifications/channels/${id}/test`, 'POST'),
    onSettled: refresh,
  })
  const remove = useMutation({
    mutationFn: (id: number) => api(`/notifications/channels/${id}`, 'DELETE'),
    onSuccess: refresh,
  })
  const data = query.data

  const submit = (e: FormEvent) => {
    e.preventDefault()
    add.mutate()
  }

  return (
    <div className="set-grid">
      <div>
        <Box title="Push">
          {data && data.channels.length > 0 && (
            <ul>
              {data.channels.map((c) => (
                <Row
                  key={c.id}
                  icon="bell"
                  hint={
                    <>
                      {c.last_error && (
                        <span className="error">{c.last_error} It will be retried.</span>
                      )}
                      {test.variables === c.id && test.isSuccess && 'Test sent.'}
                      {test.variables === c.id && test.error && (
                        <span className="error">{test.error.message}</span>
                      )}
                    </>
                  }
                  end={
                    <span className="actions">
                      <button disabled={test.isPending} onClick={() => test.mutate(c.id)}>
                        Send test
                      </button>
                      <button disabled={remove.isPending} onClick={() => remove.mutate(c.id)}>
                        Remove
                      </button>
                    </span>
                  }
                >
                  {names[c.kind]} at {c.host}
                </Row>
              ))}
            </ul>
          )}
          <form className="rows" onSubmit={submit}>
            <ul>
              <Field icon="send" label="Send to">
                <select value={kind} onChange={(e) => setKind(e.target.value as Kind)}>
                  {Object.entries(names).map(([value, name]) => (
                    <option key={value} value={value}>
                      {name}
                    </option>
                  ))}
                </select>
              </Field>
              <li className="inside">
                <label className="address">
                  {addresses[kind][0]}
                  <input
                    type="url"
                    value={url}
                    onChange={(e) => setUrl(e.target.value)}
                    placeholder={addresses[kind][1]}
                    required
                  />
                </label>
                {kind === 'ntfy' && (
                  <label className="address">
                    Access token, for a protected topic
                    <input
                      type="password"
                      value={token}
                      onChange={(e) => setToken(e.target.value)}
                      autoComplete="off"
                    />
                  </label>
                )}
              </li>
            </ul>
            <ErrorNote error={add.error ?? remove.error ?? query.error} />
            <p className="foot">
              <button className="go" disabled={add.isPending}>
                Add
              </button>
            </p>
          </form>
        </Box>
      </div>
      <div>
        <Box title="RSS feed">
          {data?.feed ? (
            <>
              <div className="inside">
                <label className="address">
                  Your feed address
                  <input readOnly value={data.feed} onFocus={(e) => e.target.select()} />
                  <small>Anyone who has this address can read your feed.</small>
                </label>
              </div>
              <ul>
                <Action
                  icon="scan"
                  disabled={feed.isPending}
                  onClick={() => {
                    if (confirm('Make a new address? Readers using the old one will stop updating.')) {
                      feed.mutate(true)
                    }
                  }}
                >
                  New address
                </Action>
                <Action icon="stop" disabled={feed.isPending} onClick={() => feed.mutate(false)}>
                  Turn off feed
                </Action>
              </ul>
            </>
          ) : (
            <ul>
              <Action icon="rss" disabled={!data || feed.isPending} onClick={() => feed.mutate(true)}>
                Create feed address
              </Action>
            </ul>
          )}
          <ErrorNote error={feed.error} />
          <p className="side-hint quiet">
            New releases from artists you follow, once each, on the day they come out.
          </p>
        </Box>
      </div>
    </div>
  )
}
