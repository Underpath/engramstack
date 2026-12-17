import { useMutation, useQuery, useQueryClient } from '@tanstack/react-query'
import { Link, useSearch } from '@tanstack/react-router'
import { useEffect, useRef, useState, type ReactNode } from 'react'
import { api, type Library, type Prefs, type Settings, type User } from '../api'
import { CoverOrder } from '../covers'
import { Glyph } from '../icons'
import { Notifications } from '../notifications'
import { prefsBoxes } from '../prefs'
import { isScanning, useLibraries, useMatching, useSession } from '../queries'
import { timestamp, useStatuses } from '../releases'
import { Action, Box, Field, Fold, Row } from '../rows'
import { ErrorNote, Loading, useModal, useTitle } from '../ui'

/** A mutation that refreshes the named queries when it succeeds. */
function useAction<T>(fn: (input: T) => Promise<unknown>, ...refresh: string[]) {
  const client = useQueryClient()
  return useMutation({
    mutationFn: fn,
    onSuccess: () =>
      Promise.all(refresh.map((key) => client.invalidateQueries({ queryKey: [key] }))),
  })
}

const useUsers = (enabled: boolean) =>
  useQuery({ queryKey: ['users'], queryFn: () => api<User[]>('/users'), enabled })

const tabs = [
  ['library', 'Library', 'folder'],
  ['releases', 'Releases', 'disc'],
  ['notifications', 'Notifications', 'bell'],
  ['account', 'Account', 'person'],
  ['about', 'About', 'info'],
] as const

export type SettingsSearch = { tab?: (typeof tabs)[number][0] }

export const settingsTab = (value: unknown) => tabs.find(([id]) => id === value)?.[0]

/** Laid out as an album page is: the sections down one side, the chosen one beside them. */
export function SettingsPage(): ReactNode {
  useTitle('Settings')
  const user = useSession().data!.user!
  const open = useSearch({ from: '/settings' }).tab ?? 'library'
  return (
    <div className="settings-page">
      <aside>
        <h1>Settings</h1>
        <nav className="box side" aria-label="Settings sections">
          <ul>
            {tabs.map(([id, name, icon]) => (
              <li key={id}>
                <Link
                  to="/settings"
                  search={{ tab: id }}
                  replace
                  className="side-row section-link"
                  aria-current={id === open ? 'page' : undefined}
                >
                  <Glyph name={icon} />
                  <span className="side-name">{name}</span>
                </Link>
              </li>
            ))}
          </ul>
        </nav>
      </aside>
      <div className="settings-main">
        <h2 className="section-title">{tabs.find(([id]) => id === open)?.[1]}</h2>
        {open === 'library' && (
          <div className="set-grid">
            <div>
              <Libraries user={user} />
              <AddMusic user={user} />
              <MatchingProgress />
            </div>
            <div>
              <CoverOrder />
              {user.is_admin && <Instance />}
            </div>
          </div>
        )}
        {open === 'releases' && <Releases />}
        {open === 'notifications' && <Notifications />}
        {open === 'account' && (
          <div className="set-grid">
            <div>
              <Account user={user} />
            </div>
            {user.is_admin && (
              <div>
                <People me={user} />
              </div>
            )}
          </div>
        )}
        {open === 'about' && (
          <div className="set-grid">
            <div>
              <About />
            </div>
          </div>
        )}
      </div>
    </div>
  )
}

/** What a person wants to hear about, and the statuses they file things under. */
function Releases() {
  const client = useQueryClient()
  const prefs = useQuery({ queryKey: ['preferences'], queryFn: () => api<Prefs>('/preferences') })
  const statuses = useStatuses()
  const refresh = () => {
    for (const key of ['preferences', 'statuses', 'new', 'artist', 'release']) {
      client.invalidateQueries({ queryKey: [key] })
    }
  }
  const save = useMutation({
    mutationFn: (value: Prefs) => api('/preferences', 'PUT', value),
    onSuccess: refresh,
  })
  const add = useMutation({
    mutationFn: (name: string) => api('/statuses', 'POST', { name }),
    onSuccess: () => {
      setName('')
      refresh()
    },
  })
  const remove = useMutation({
    mutationFn: (id: number) => api(`/statuses/${id}`, 'DELETE'),
    onSuccess: refresh,
  })
  const [name, setName] = useState('')
  const boxes = prefs.data
    ? prefsBoxes({ value: prefs.data, onChange: (patch) => save.mutate({ ...prefs.data, ...patch }) })
    : undefined
  return (
    <>
      <p className="quiet set-note">These apply to every artist you have not set separately.</p>
      <ErrorNote error={prefs.error ?? save.error} />
      <div className="set-grid">
        <div>
          {boxes?.types}
          {boxes?.recordings}
          {boxes?.news}
        </div>
        <div>
          {boxes?.extras}
          <Box title="Statuses">
            <ul>
              {statuses.data?.map((s) => (
                <Row
                  key={s.id}
                  icon="listen"
                  end={
                    !s.builtin && (
                      <button
                        disabled={remove.isPending}
                        onClick={() => {
                          if (
                            confirm(`Remove “${s.name}”? Releases filed under it lose that status.`)
                          ) {
                            remove.mutate(s.id)
                          }
                        }}
                      >
                        Remove
                      </button>
                    )
                  }
                >
                  {s.name}
                </Row>
              ))}
            </ul>
            <ul>
              <Fold icon="more" label="Add a status">
                <form
                  onSubmit={(e) => {
                    e.preventDefault()
                    add.mutate(name)
                  }}
                >
                  <label>
                    Name
                    <input value={name} onChange={(e) => setName(e.target.value)} maxLength={40} />
                  </label>
                  <button className="primary" disabled={!name.trim() || add.isPending}>
                    Add status
                  </button>
                </form>
              </Fold>
            </ul>
            <ErrorNote error={add.error ?? remove.error} />
          </Box>
        </div>
      </div>
    </>
  )
}

function MatchingProgress() {
  const { data: m, error } = useMatching()
  const rows: ['check' | 'clock' | 'question' | 'stop', string, number][] = m
    ? [
        ['check', 'Matched', m.matched],
        ['clock', 'Waiting', m.pending],
        ['question', 'To review', m.review + m.unmatched],
        ...(m.rejected > 0
          ? [['stop', 'Not on MusicBrainz', m.rejected] as ['stop', string, number]]
          : []),
      ]
    : []
  return (
    <Box title="Matching">
      <ErrorNote error={error} />
      {m && (
        <>
          {!m.enabled && (
            <p className="notice">
              Matching is off. Set MUSICBRAINZ_CONTACT in the server’s .env file and restart the
              app.
            </p>
          )}
          <ul>
            {rows.map(([icon, name, count]) => (
              <Row
                key={name}
                icon={icon}
                end={<strong className="value num">{count.toLocaleString()}</strong>}
              >
                {name}
              </Row>
            ))}
          </ul>
          {m.enabled && m.problem && (
            <p className="quiet side-hint">Last attempt: {m.problem} It will be retried.</p>
          )}
        </>
      )}
    </Box>
  )
}

function Libraries({ user }: { user: User }) {
  const libraries = useLibraries()
  if (libraries.error) return <ErrorNote error={libraries.error} />
  if (libraries.isPending) return <Loading />
  if (libraries.data?.length === 0) {
    return (
      <Box title="No libraries yet">
        <p className="side-hint quiet">
          {user.is_admin ? 'Add a folder or a server below.' : 'Your admin can add one for you.'}
        </p>
      </Box>
    )
  }
  return libraries.data?.map((l) => <LibraryBox key={l.id} library={l} user={user} />)
}

function scanSummary(l: Library) {
  const scan = l.scan
  if (!scan) return 'Not scanned yet.'
  if (scan.status === 'queued') return 'Waiting to scan.'
  if (scan.status === 'running')
    return scan.files_seen === 0
      ? 'Scanning: finding files.'
      : `Scanning: ${scan.files_checked.toLocaleString()} of ${scan.files_seen.toLocaleString()} files.`
  const when = scan.finished_at ? timestamp(scan.finished_at) : ''
  if (scan.status === 'aborted') return `Scan stopped ${when}.`
  if (scan.status === 'failed') return `Scan failed ${when}.`
  return `Scanned ${when}, ${scan.files_read.toLocaleString()} read, ${scan.files_removed.toLocaleString()} removed.`
}

function Value({ n, warn }: { n: number; warn?: boolean }) {
  return <strong className={warn ? 'value num warn' : 'value num'}>{n.toLocaleString()}</strong>
}

function LibraryBox({ library: l, user }: { library: Library; user: User }) {
  const [editing, setEditing] = useState(false)
  const [showIssues, setShowIssues] = useState(false)
  const member = l.members.includes(user.id)
  const server = l.kind === 'subsonic'
  // Server accounts belong to one person; folders are looked after by admins.
  const manage = server ? member : user.is_admin
  const scan = useAction(
    (force: boolean) => api(`/libraries/${l.id}/scan`, 'POST', { force }),
    'libraries',
  )
  const remove = useAction(
    () => api(`/libraries/${l.id}`, 'DELETE'),
    'libraries',
    'albums',
    'artists',
  )
  const issues = useQuery({
    queryKey: ['issues', l.id],
    queryFn: () => api<{ path: string; reason: string }[]>(`/libraries/${l.id}/issues`),
    enabled: showIssues,
  })
  return (
    <Box title={l.name}>
      <ul>
        {l.path !== null && <Row icon="folder">{l.path || 'The whole music directory'}</Row>}
        {l.url !== null && (
          <Row icon="server">
            {l.url} as {l.username}
          </Row>
        )}
        <Row icon="clock">{scanSummary(l)}</Row>
      </ul>
      {l.scan?.message && <p className="notice">{l.scan.message}</p>}
      <ul>
        <Row icon="albums" end={<Value n={l.albums} />}>
          Albums
        </Row>
        {l.scan && (
          <Row icon="media" end={<Value n={l.scan.files_seen} />}>
            {server ? 'Tracks' : 'Files'}
          </Row>
        )}
        {/* The count is what opens the list, where there is one to open. */}
        {member && l.issues > 0 ? (
          <Action
            icon="warn"
            onClick={() => setShowIssues(!showIssues)}
            aria-expanded={showIssues}
            end={<Value n={l.issues} warn />}
          >
            {showIssues ? 'Hide problems' : 'Problems'}
          </Action>
        ) : (
          member && (
            <Row icon="warn" end={<Value n={0} />}>
              Problems
            </Row>
          )
        )}
      </ul>
      {showIssues && (
        <ul className="issues">
          {issues.data?.map((i, n) => (
            <li key={n}>
              {i.path && <span className="path">{i.path}</span>}
              <span className="quiet">{i.reason}</span>
            </li>
          ))}
        </ul>
      )}
      <ul>
        <Action icon="scan" onClick={() => scan.mutate(false)} disabled={isScanning(l)}>
          Scan now
        </Action>
        {l.scan?.status === 'aborted' && (
          <Action
            icon="warn"
            onClick={() => {
              if (confirm(`Scan ${l.name} and accept that the missing files are gone?`))
                scan.mutate(true)
            }}
          >
            Scan and accept removals
          </Action>
        )}
        {manage && (
          <>
            <Action icon="note" onClick={() => setEditing(!editing)} aria-expanded={editing}>
              Edit
            </Action>
            <Action
              icon="trash"
              onClick={() => {
                const kept = server ? 'The server is not touched.' : 'Your files are not touched.'
                if (confirm(`Remove ${l.name} from Engramstack? ${kept}`))
                  remove.mutate(undefined)
              }}
            >
              Remove
            </Action>
          </>
        )}
      </ul>
      <ErrorNote error={scan.error ?? remove.error} />
      {editing &&
        (server ? (
          <ServerForm library={l} done={() => setEditing(false)} />
        ) : (
          <EditLibrary library={l} me={user} done={() => setEditing(false)} />
        ))}
    </Box>
  )
}

function Members({ me, selected }: { me: User; selected: number[] }) {
  const users = useUsers(true)
  if (!users.data) return <Loading />
  return (
    <fieldset>
      <legend>Belongs to</legend>
      {users.data.map((u) => (
        <label key={u.id} className="inline">
          <input type="checkbox" name="member" value={u.id} defaultChecked={selected.includes(u.id)} />
          {u.id === me.id ? `${u.username} (you)` : u.username}
        </label>
      ))}
    </fieldset>
  )
}

const members = (form: FormData) => form.getAll('member').map(Number)

function EditLibrary({ library: l, me, done }: { library: Library; me: User; done: () => void }) {
  const save = useAction(
    async (form: FormData) => {
      await api(`/libraries/${l.id}`, 'PATCH', { name: form.get('name'), members: members(form) })
      done()
    },
    'libraries',
    'albums',
    'artists',
  )
  return (
    <form
      onSubmit={(e) => {
        e.preventDefault()
        save.mutate(new FormData(e.currentTarget))
      }}
    >
      <label>
        Name
        <input name="name" defaultValue={l.name} maxLength={80} required />
      </label>
      <Members me={me} selected={l.members} />
      <ErrorNote error={save.error} />
      <button className="primary">Save library</button>
    </form>
  )
}

function AddMusic({ user }: { user: User }) {
  const [adding, setAdding] = useState<'folder' | 'server'>()
  const done = () => setAdding(undefined)
  return (
    <Box title="Add music">
      {adding !== 'server' && (
        <ul>
          {user.is_admin && (
            <Action icon="more" onClick={() => setAdding('folder')}>
              Add a library
            </Action>
          )}
          <Action icon="server" onClick={() => setAdding('server')}>
            Connect a Subsonic server
          </Action>
        </ul>
      )}
      {adding === 'folder' && <AddLibrary me={user} done={done} />}
      {adding === 'server' && <ServerForm done={done} />}
    </Box>
  )
}

/** Connects a server account, or changes one. */
function ServerForm({ library: l, done }: { library?: Library; done: () => void }) {
  const save = useAction(
    async (form: FormData) => {
      const body = Object.fromEntries(form)
      await api(l ? `/subsonic/${l.id}` : '/subsonic', l ? 'PATCH' : 'POST', body)
      done()
    },
    'libraries',
  )
  return (
    <form
      onSubmit={(e) => {
        e.preventDefault()
        save.mutate(new FormData(e.currentTarget))
      }}
    >
      <label>
        Name
        <input name="name" defaultValue={l?.name ?? 'My server'} maxLength={80} required />
      </label>
      <label>
        Server address
        <input name="url" type="url" defaultValue={l?.url ?? ''} required />
        <small>As the app reaches it, such as http://music.lan:4747. Not localhost.</small>
      </label>
      <label>
        User name
        <input name="username" defaultValue={l?.username ?? ''} autoComplete="off" required />
      </label>
      <label>
        Password
        <input name="password" type="password" autoComplete="new-password" required={!l} />
        {l && <small>Leave empty to keep the saved one.</small>}
      </label>
      <ErrorNote error={save.error} />
      <div className="actions">
        <button className="primary" disabled={save.isPending}>
          {l ? 'Save server' : 'Connect'}
        </button>
        <button type="button" onClick={done}>
          Cancel
        </button>
      </div>
    </form>
  )
}

/** Browses the music directory one folder at a time, and adds the one that is open. */
function AddLibrary({ me, done }: { me: User; done: () => void }) {
  const { dialog, modal } = useModal(done)
  const [path, setPath] = useState('')
  const [filter, setFilter] = useState('')
  const list = useRef<HTMLDivElement>(null)
  const folders = useQuery({
    queryKey: ['folders', path],
    queryFn: () => api<string[]>(`/folders?path=${encodeURIComponent(path)}`),
  })
  const libraries = useLibraries()
  const added = new Set(libraries.data?.filter((l) => l.kind === 'folder').map((l) => l.path))
  const add = useAction(
    async (form: FormData) => {
      await api('/libraries', 'POST', { name: form.get('name'), path, members: members(form) })
      done()
    },
    'libraries',
  )
  const parts = path ? path.split('/') : []
  const found = folders.data?.filter((name) =>
    name.toLocaleLowerCase().includes(filter.toLocaleLowerCase()),
  )
  const go = (to: string) => {
    setPath(to)
    setFilter('')
    add.reset()
  }
  // The row that was pressed has gone: keep the keyboard in the list.
  useEffect(() => list.current!.focus(), [path])
  const where = ['Music', ...parts].join(' / ')

  return (
    <dialog {...modal} className="picker" aria-labelledby="picker-title">
      <header>
        <h2 id="picker-title">Choose a folder</h2>
        <nav className="trail" aria-label="Where you are">
          {['Music', ...parts].map((part, i) => (
            <button
              key={i}
              type="button"
              aria-current={i === parts.length ? 'location' : undefined}
              onClick={() => go(parts.slice(0, i).join('/'))}
            >
              {part}
            </button>
          ))}
        </nav>
        <div className="picker-bar">
          <button
            type="button"
            aria-label="Up one folder"
            disabled={!path}
            onClick={() => go(parts.slice(0, -1).join('/'))}
          >
            <Glyph name="up" />
          </button>
          <input
            type="search"
            aria-label="Find a folder here"
            placeholder="Find a folder here"
            value={filter}
            onChange={(e) => setFilter(e.target.value)}
          />
        </div>
      </header>
      <div className="picker-list" ref={list} tabIndex={-1} key={path}>
        <ErrorNote error={folders.error} />
        {folders.isPending && <Loading />}
        {found?.length === 0 && (
          <p className="quiet">
            {filter
              ? 'No folder here has that in its name.'
              : 'No folders inside. Everything here will be scanned.'}
          </p>
        )}
        <ul>
          {found?.map((name) => {
            const to = path ? `${path}/${name}` : name
            return (
              <li key={name}>
                <button type="button" onClick={() => go(to)}>
                  <Glyph name="folder" />
                  <span>{name}</span>
                  {added.has(to) ? <small>Already added</small> : <Glyph name="next" />}
                </button>
              </li>
            )
          })}
        </ul>
      </div>
      <form
        onSubmit={(e) => {
          e.preventDefault()
          add.mutate(new FormData(e.currentTarget))
        }}
      >
        <p>
          {added.has(path) ? (
            <>
              <strong>{where}</strong> is already a library.
            </>
          ) : (
            <>
              Scan <strong>{where}</strong> and everything inside it.
            </>
          )}
        </p>
        <label>
          Name
          <input
            name="name"
            key={path}
            defaultValue={parts.at(-1) ?? 'Music'}
            maxLength={80}
            required
          />
        </label>
        <Members me={me} selected={[me.id]} />
        <ErrorNote error={add.error} />
        <div className="actions">
          <button className="primary" disabled={add.isPending || added.has(path)}>
            Add and scan
          </button>
          <button type="button" onClick={() => dialog.current!.close()}>
            Cancel
          </button>
        </div>
      </form>
    </dialog>
  )
}

function People({ me }: { me: User }) {
  const users = useUsers(true)
  const add = useAction(async (form: HTMLFormElement) => {
    const data = new FormData(form)
    await api('/users', 'POST', {
      username: data.get('username'),
      password: data.get('password'),
      is_admin: data.get('is_admin') === 'on',
    })
    form.reset()
  }, 'users')
  const remove = useAction(
    (id: number) => api(`/users/${id}`, 'DELETE'),
    'users',
    'libraries',
  )
  return (
    <Box title="People">
      <ul>
        {users.data?.map((u) => (
          <Row
            key={u.id}
            icon="person"
            hint={u.is_admin && 'Admin'}
            end={
              u.id !== me.id && (
                <button
                  onClick={() => {
                    if (confirm(`Delete the account ${u.username}?`)) remove.mutate(u.id)
                  }}
                >
                  Delete
                </button>
              )
            }
          >
            {u.username}
          </Row>
        ))}
      </ul>
      <ul>
        <Fold icon="more" label="Add a person">
          <form
            onSubmit={(e) => {
              e.preventDefault()
              add.mutate(e.currentTarget)
            }}
          >
            <label>
              Name
              <input name="username" autoComplete="off" maxLength={40} required />
            </label>
            <label>
              Password
              <input name="password" type="password" autoComplete="new-password" minLength={8} required />
            </label>
            <label className="inline">
              <input type="checkbox" name="is_admin" />
              Can manage libraries, people and limits
            </label>
            <button className="primary">Add person</button>
          </form>
        </Fold>
      </ul>
      <ErrorNote error={add.error ?? remove.error} />
    </Box>
  )
}

const MB = 1024 * 1024

function Instance() {
  const query = useQuery({ queryKey: ['settings'], queryFn: () => api<Settings>('/settings') })
  const save = useAction(
    (form: FormData) =>
      api('/settings', 'PUT', {
        max_image_side: Number(form.get('side')),
        max_image_bytes: Math.round(Number(form.get('mb')) * MB),
        scan_interval_minutes: Math.round(Number(form.get('hours')) * 60),
        max_vanished_percent: Number(form.get('vanished')),
      }),
    'settings',
  )
  const s = query.data
  return (
    <Box title="Scanning and cover limits">
      <ErrorNote error={query.error} />
      {s && (
        <form
          className="rows"
          key={JSON.stringify(s)}
          onSubmit={(e) => {
            e.preventDefault()
            save.mutate(new FormData(e.currentTarget))
          }}
        >
          <ul>
            <Field icon="clock" label="Scan every, hours" hint="0 turns scheduled scans off">
              <input name="hours" type="number" min={0} max={720} step="any" defaultValue={s.scan_interval_minutes / 60} required />
            </Field>
            <Field icon="warn" label="Stop a scan if this share of files has gone, %">
              <input name="vanished" type="number" min={1} max={100} defaultValue={s.max_vanished_percent} required />
            </Field>
            <Field icon="ruler" label="Largest cover, pixels per side">
              <input name="side" type="number" min={100} max={12000} defaultValue={s.max_image_side} required />
            </Field>
            <Field icon="image" label="Largest cover file, MB">
              <input name="mb" type="number" min={0.1} max={100} step="any" defaultValue={+(s.max_image_bytes / MB).toFixed(2)} required />
            </Field>
          </ul>
          <ErrorNote error={save.error} />
          {save.isSuccess && <p role="status">Settings saved.</p>}
          <p className="foot">
            <button className="go">Save settings</button>
          </p>
        </form>
      )}
    </Box>
  )
}

function About() {
  const version = useSession().data?.version
  return (
    <Box title="Engramstack">
      <ul>
        <Row icon="status" end={<strong className="value num">{version ?? ''}</strong>}>
          Version
        </Row>
        <Row icon="web">
          <a href="https://github.com/Underpath/engramstack" target="_blank" rel="noreferrer">
            Source and releases
          </a>
        </Row>
      </ul>
      <p className="quiet side-hint">
        Album details come from{' '}
        <a href="https://musicbrainz.org" target="_blank" rel="noreferrer">
          MusicBrainz
        </a>
        , and covers from the{' '}
        <a href="https://coverartarchive.org" target="_blank" rel="noreferrer">
          Cover Art Archive
        </a>
        .
      </p>
    </Box>
  )
}

function Account({ user }: { user: User }) {
  const client = useQueryClient()
  const change = useAction(async (form: HTMLFormElement) => {
    const data = new FormData(form)
    await api('/account/password', 'POST', { current: data.get('current'), new: data.get('new') })
    form.reset()
  })
  const signOut = useMutation({
    mutationFn: () => api('/logout', 'POST'),
    onSuccess: () => {
      history.replaceState(null, '', '/')
      client.resetQueries()
    },
  })
  return (
    <Box title="Your account">
      <ul>
        <Row icon="person">Signed in as {user.username}</Row>
      </ul>
      <ul>
        <Fold icon="key" label="Change password">
          <form
            onSubmit={(e) => {
              e.preventDefault()
              change.mutate(e.currentTarget)
            }}
          >
            <label>
              Current password
              <input name="current" type="password" autoComplete="current-password" required />
            </label>
            <label>
              New password
              <input name="new" type="password" autoComplete="new-password" minLength={8} required />
            </label>
            <ErrorNote error={change.error} />
            {change.isSuccess && <p role="status">Password changed.</p>}
            <button className="primary">Change password</button>
          </form>
        </Fold>
        <Action icon="out" onClick={() => signOut.mutate()}>
          Sign out
        </Action>
      </ul>
    </Box>
  )
}
