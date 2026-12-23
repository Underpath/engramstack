import { useQuery } from '@tanstack/react-query'
import { Link, useLocation, useNavigate } from '@tanstack/react-router'
import { useEffect, useRef, useState, type ReactNode } from 'react'
import { Sleeve } from './AlbumGrid'
import { api, type Hits } from './api'
import { Clearable } from './ui'

/** Search from anywhere: a few artists, albums and tracks, as you type. */
export function SearchBox() {
  const [text, setText] = useState('')
  const [needle, setNeedle] = useState('')
  const [open, setOpen] = useState(false)
  const input = useRef<HTMLInputElement>(null)
  const navigate = useNavigate()
  const path = useLocation({ select: (l) => l.pathname })

  useEffect(() => {
    const timer = setTimeout(() => setNeedle(text.trim()), 200)
    return () => clearTimeout(timer)
  }, [text])
  useEffect(() => setOpen(false), [path])
  // "/" jumps to the search field, unless something is being typed already.
  useEffect(() => {
    const key = (e: KeyboardEvent) => {
      const typing = (e.target as HTMLElement).closest('input, textarea, select')
      if (e.key !== '/' || typing) return
      e.preventDefault()
      input.current?.focus()
    }
    window.addEventListener('keydown', key)
    return () => window.removeEventListener('keydown', key)
  }, [])

  const query = useQuery({
    queryKey: ['search', needle],
    queryFn: () => api<Hits>(`/search?q=${encodeURIComponent(needle)}`),
    enabled: needle.length > 0,
    placeholderData: (previous) => previous,
  })
  const hits = needle ? query.data : undefined
  const nothing = hits && !hits.artists.length && !hits.albums.length && !hits.tracks.length
  const close = () => {
    setOpen(false)
    setText('')
    input.current?.blur()
  }

  return (
    <form
      className="search"
      role="search"
      onSubmit={(e) => {
        e.preventDefault()
        const q = text.trim()
        if (!q) return
        close()
        navigate({ to: '/', search: { q } })
      }}
      onKeyDown={(e) => e.key === 'Escape' && close()}
      onBlur={(e) => !e.currentTarget.contains(e.relatedTarget) && setOpen(false)}
    >
      <Clearable
        inputRef={input}
        value={text}
        onValue={(v) => {
          setText(v)
          setOpen(v !== '')
        }}
        onFocus={() => setOpen(true)}
        placeholder="Search"
        aria-label="Search artists, albums, tracks and composers"
        maxLength={100}
        autoComplete="off"
      />
      {open && hits && (
        <div className="results">
          {nothing && <p className="quiet">Nothing by that name.</p>}
          <Group name="Artists" empty={!hits.artists.length}>
            {hits.artists.map((a) => (
              <li key={a.id}>
                <Link to="/artists/$id" params={{ id: String(a.id) }} onClick={close}>
                  <Sleeve album={{ title: a.name, cover_id: a.image_id }} size={250} />
                  <span>{a.name}</span>
                </Link>
              </li>
            ))}
          </Group>
          <Group name="Albums" empty={!hits.albums.length}>
            {hits.albums.map((a) => (
              <li key={a.id ?? a.release_group_id}>
                <Link
                  {...(a.id === null
                    ? { to: '/releases/$id', params: { id: a.release_group_id! } }
                    : { to: '/albums/$id', params: { id: String(a.id) } })}
                  onClick={close}
                >
                  <Sleeve album={a} size={250} />
                  <span>
                    {a.title}
                    <small>{[a.artist, a.year].filter(Boolean).join(', ')}</small>
                  </span>
                </Link>
              </li>
            ))}
          </Group>
          <Group name="Tracks" empty={!hits.tracks.length}>
            {hits.tracks.map((t, i) => (
              <li key={i}>
                <Link to="/albums/$id" params={{ id: String(t.album_id) }} onClick={close}>
                  <Sleeve album={{ title: t.album, cover_id: t.cover_id }} size={250} />
                  <span>
                    {t.title}
                    <small>
                      {t.composer ? `Composed by ${t.composer}` : t.artist}, on {t.album}
                    </small>
                  </span>
                </Link>
              </li>
            ))}
          </Group>
          {!nothing && <button className="all">Show all matching albums</button>}
        </div>
      )}
    </form>
  )
}

function Group({ name, empty, children }: { name: string; empty: boolean; children: ReactNode }) {
  if (empty) return null
  return (
    <section>
      <h3>{name}</h3>
      <ul>{children}</ul>
    </section>
  )
}
