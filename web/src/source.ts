import type { CollectionSearch } from './pages/Collection'

/** The list an album or artist page was opened from, which left and right step through. */
export type Source =
  | { list: 'collection'; search: CollectionSearch }
  | { list: 'wishlist'; sort: string }
  | { list: 'upgrades'; sort: string }
  | { list: 'new'; text: string }
  /** An artist's albums in the collection, or their releases that are not in it. */
  | { list: 'artist'; artist: number; name: string; owned: boolean }
  | { list: 'artists'; text: string; show?: string }

declare module '@tanstack/react-router' {
  // Kept with the history entry, so it survives a reload and going back.
  interface HistoryState {
    crate?: Source
  }
}
