import { useMutation, useQuery, useQueryClient } from '@tanstack/react-query'
import { Link, useNavigate, useSearch } from '@tanstack/react-router'
import { useState, type FormEvent, type ReactNode } from 'react'
import { api, type FoundArtist } from '../api'
import { Glyph } from '../icons'
import { StoreLink } from '../sites'
import { Empty, ErrorNote, Loading, useTitle } from '../ui'
import { facts } from './Artists'

export type AddArtistSearch = { q?: string }

/** "Group, Finland, active since 1996, from Kitee", from whatever MusicBrainz knows. */
const about = (a: FoundArtist) =>
  [facts(a), a.from && `from ${a.from}`, a.gender].filter(Boolean).join(', ')

const choices = [
  ['new', 'Follow new', 'star'],
  ['all', 'Follow all', 'albums'],
  ['none', 'Don’t follow', 'person'],
] as const

/** Looks artists up on MusicBrainz, to follow one with nothing in the collection. */
export function AddArtist(): ReactNode {
  useTitle('Add artist')
  // The name searched for is in the address, so coming back shows the same list.
  const { q }: AddArtistSearch = useSearch({ from: '/artists/add' })
  const navigate = useNavigate({ from: '/artists/add' })
  const client = useQueryClient()
  const [text, setText] = useState(q ?? '')
  const search = useQuery({
    queryKey: ['find-artists', q],
    queryFn: () => api<FoundArtist[]>(`/artists/search?q=${encodeURIComponent(q ?? '')}`),
    enabled: !!q,
  })
  const add = useMutation({
    mutationFn: (body: { mbid: string; follow: (typeof choices)[number][0] }) =>
      api<{ id: number }>('/artists', 'POST', body),
    onSuccess: ({ id }) => {
      for (const key of ['artists', 'artist', 'new', 'find-artists']) {
        client.invalidateQueries({ queryKey: [key] })
      }
      navigate({ to: '/artists/$id', params: { id: String(id) } })
    },
  })
  const find = (e: FormEvent) => {
    e.preventDefault()
    const name = text.trim()
    if (!name) return
    // Asking again for the same name is how a busy MusicBrainz is retried.
    if (name === q) search.refetch()
    else navigate({ search: { q: name }, replace: true })
  }
  return (
    <>
      <header className="toolbar">
        <h1>Add artist</h1>
      </header>
      <div className="narrow">
        <section className="box">
          <p className="quiet">
            Add someone who is not in your collection. “Follow new” puts what they release from today
            on the New tab; “Follow all” puts everything they have released there too.
          </p>
          <form className="inline-form" onSubmit={find}>
            <label>
              Name
              <input
                type="search"
                value={text}
                onChange={(e) => setText(e.target.value)}
                maxLength={200}
                autoFocus
              />
            </label>
            <button className="go" disabled={!text.trim() || search.isFetching}>
              Search
            </button>
          </form>
        </section>
        <ErrorNote error={search.error ?? add.error} />
        {search.isFetching && <Loading />}
        {search.data?.length === 0 && <Empty title="MusicBrainz has no artist by that name" />}
        <ul className="found">
          {search.data?.map((a) => (
            <li key={a.mbid} className="box">
              <div className="hit-what">
                <h2>{a.name}</h2>
                {a.disambiguation && <p>{a.disambiguation}</p>}
                {about(a) && <p>{about(a)}</p>}
                {a.genres.length > 0 && <p className="quiet">{a.genres.join(', ')}</p>}
                {a.aliases.length > 0 && (
                  <p className="quiet">Also known as {a.aliases.join(', ')}</p>
                )}
              </div>
              <div className="hit-actions side">
                {a.id !== null ? (
                  <Link to="/artists/$id" params={{ id: String(a.id) }} className="side-row">
                    <Glyph name="person" />
                    <span className="side-name">In your artists</span>
                  </Link>
                ) : (
                  <div role="group" aria-label={`Add ${a.name}`}>
                    {choices.map(([follow, label, glyph]) => (
                      <button
                        key={follow}
                        className="side-row"
                        disabled={add.isPending}
                        onClick={() => add.mutate({ mbid: a.mbid, follow })}
                      >
                        <Glyph name={glyph} />
                        <span className="side-name">{label}</span>
                      </button>
                    ))}
                  </div>
                )}
                <ul className="wish-stores">
                  <StoreLink site="MusicBrainz" href={`https://musicbrainz.org/artist/${a.mbid}`} />
                </ul>
              </div>
            </li>
          ))}
        </ul>
      </div>
    </>
  )
}
