import './styles.css'
import { QueryCache, QueryClient, QueryClientProvider } from '@tanstack/react-query'
import {
  createRootRoute,
  createRoute,
  createRouter,
  Link,
  Outlet,
  RouterProvider,
} from '@tanstack/react-router'
import { StrictMode } from 'react'
import { createRoot } from 'react-dom/client'
import { ApiError } from './api'
import { Wall } from './Backdrop'
import { Crate } from './Crate'
import { ScanStatus } from './ScanStatus'
import { SearchBox } from './Search'
import { AddArtist, type AddArtistSearch } from './pages/AddArtist'
import { AlbumDetail } from './pages/Album'
import { ArtistPage, Artists, artistViews, type ArtistsSearch } from './pages/Artists'
import { Collection, type CollectionSearch } from './pages/Collection'
import { Review } from './pages/Match'
import { New } from './pages/New'
import { ReleasePage } from './pages/Release'
import { Icon } from './icons'
import { UpgradesPage, type UpgradesSearch } from './pages/Upgrades'
import { Wishlist, type WishlistSearch } from './pages/Wishlist'
import { SettingsPage, settingsTab, type SettingsSearch } from './pages/Settings'
import { SignIn } from './pages/SignIn'
import { useMatching, useSession } from './queries'
import { ErrorNote, Loading, NotFound } from './ui'

const client: QueryClient = new QueryClient({
  queryCache: new QueryCache({
    onError: (error) => {
      // A session that ended elsewhere brings back the sign-in page.
      if (error instanceof ApiError && error.status === 401) client.resetQueries()
    },
  }),
  defaultOptions: {
    queries: {
      staleTime: 30_000,
      retry: (count, error) => count < 2 && !(error instanceof ApiError && error.status < 500),
    },
  },
})

/** Shown only while something needs a decision. */
function ReviewLink() {
  const matching = useMatching()
  const waiting = matching.data ? matching.data.review + matching.data.unmatched : 0
  if (waiting === 0) return null
  return (
    <Link to="/review">
      <Icon name="Review" />
      Review <span className="num">{waiting.toLocaleString()}</span>
    </Link>
  )
}

function Shell() {
  const session = useSession()
  if (session.error)
    return (
      <main className="signin">
        <ErrorNote error={session.error} />
      </main>
    )
  if (!session.data) return <Loading />
  if (!session.data.user) return <SignIn setup={session.data.setup_required} />
  return (
    <>
      <Wall />
      <nav className="bar">
        <Link to="/" className="brand">
          Engramstack
        </Link>
        <div className="links">
          <Link to="/" activeOptions={{ exact: true, includeSearch: false }}>
            <Icon name="Collection" />
            Collection
          </Link>
          <Link to="/new">
            <Icon name="New" />
            New
          </Link>
          <Link to="/artists">
            <Icon name="Artists" />
            Artists
          </Link>
          <Link to="/wishlist">
            <Icon name="Wishlist" />
            Wishlist
          </Link>
          <Link to="/upgrades">
            <Icon name="Upgrades" />
            Upgrades
          </Link>
          <ReviewLink />
          <Link to="/settings">
            <Icon name="Settings" />
            Settings
          </Link>
        </div>
        <ScanStatus />
        <SearchBox />
      </nav>
      <main>
        <Crate />
        <div className="paged">
          <Outlet />
        </div>
      </main>
    </>
  )
}

const root = createRootRoute({
  component: Shell,
  notFoundComponent: NotFound,
})
const route = <P extends string>(path: P, component: () => React.ReactNode) =>
  createRoute({ getParentRoute: () => root, path, component })
/** A page for one thing. Stepping to the next one starts it afresh. */
const page = <P extends string>(path: P, component: () => React.ReactNode) =>
  createRoute({ getParentRoute: () => root, path, component, remountDeps: ({ params }) => params })

const collection = createRoute({
  getParentRoute: () => root,
  path: '/',
  component: Collection,
  validateSearch: (s: Record<string, unknown>): CollectionSearch => ({
    sort: typeof s.sort === 'string' ? s.sort : undefined,
    q: s.q ? String(s.q) : undefined,
    missing: s.missing === true || undefined,
    manual: s.manual === true || undefined,
    show: s.show === 'all' || s.show === 'aside' ? s.show : undefined,
    type: s.type ? String(s.type) : undefined,
    status: Number(s.status) || undefined,
    wishlisted: s.wishlisted === true || undefined,
    from: Number(s.from) || undefined,
    to: Number(s.to) || undefined,
    at: s.at ? String(s.at) : undefined,
  }),
})

const wishlist = createRoute({
  getParentRoute: () => root,
  path: '/wishlist',
  component: Wishlist,
  validateSearch: (s: Record<string, unknown>): WishlistSearch => ({
    sort: typeof s.sort === 'string' ? s.sort : undefined,
  }),
})

const upgrades = createRoute({
  getParentRoute: () => root,
  path: '/upgrades',
  component: UpgradesPage,
  validateSearch: (s: Record<string, unknown>): UpgradesSearch => ({
    sort: typeof s.sort === 'string' ? s.sort : undefined,
    q: typeof s.q === 'string' ? s.q : undefined,
  }),
})

const artists = createRoute({
  getParentRoute: () => root,
  path: '/artists',
  component: Artists,
  validateSearch: (s: Record<string, unknown>): ArtistsSearch => ({
    show: artistViews.find((v) => v && v === s.show),
  }),
})

const addArtist = createRoute({
  getParentRoute: () => root,
  path: '/artists/add',
  component: AddArtist,
  validateSearch: (s: Record<string, unknown>): AddArtistSearch => ({
    q: s.q ? String(s.q) : undefined,
  }),
})

const settings = createRoute({
  getParentRoute: () => root,
  path: '/settings',
  component: SettingsPage,
  validateSearch: (s: Record<string, unknown>): SettingsSearch => ({ tab: settingsTab(s.tab) }),
})

const router = createRouter({
  routeTree: root.addChildren([
    collection,
    route('/new', New),
    wishlist,
    upgrades,
    page('/releases/$id', ReleasePage),
    artists,
    addArtist,
    route('/review', Review),
    page('/artists/$id', ArtistPage),
    page('/albums/$id', AlbumDetail),
    settings,
  ]),
  scrollRestoration: true,
})

declare module '@tanstack/react-router' {
  interface Register {
    router: typeof router
  }
}

createRoot(document.getElementById('root')!).render(
  <StrictMode>
    <QueryClientProvider client={client}>
      <RouterProvider router={router} />
    </QueryClientProvider>
  </StrictMode>,
)
