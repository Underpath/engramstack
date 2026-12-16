/** What stands above each name in the bar along the bottom of a phone. */
const paths = {
  Collection: 'M4 4h7v7H4zM13 4h7v7h-7zM4 13h7v7H4zM13 13h7v7h-7z',
  New: 'M12 3l2.3 5.4 5.7.5-4.3 3.8 1.3 5.6-5-2.9-5 2.9 1.3-5.6L4 8.9l5.7-.5z',
  Artists: 'M16 8a4 4 0 1 1-8 0 4 4 0 0 1 8 0zM4 21c1-4 4-6 8-6s7 2 8 6',
  Wishlist: 'M12 20S4 15 4 9.5A4 4 0 0 1 12 7a4 4 0 0 1 8 2.5C20 15 12 20 12 20z',
  Upgrades: 'M12 20V5M6 11l6-6 6 6',
  Review: 'M9.5 9a2.5 2.5 0 1 1 3.5 2.3c-.7.3-1 .9-1 1.7v.5M12 17v.5M21 12a9 9 0 1 1-18 0 9 9 0 0 1 18 0z',
  Settings: 'M4 7h10M18 7h2M4 17h2M10 17h10M18 7a2 2 0 1 1-4 0 2 2 0 0 1 4 0zM10 17a2 2 0 1 1-4 0 2 2 0 0 1 4 0z',
}

export function Icon({ name }: { name: keyof typeof paths }) {
  return (
    <svg className="nav-icon" viewBox="0 0 24 24" aria-hidden="true">
      <path d={paths[name]} />
    </svg>
  )
}

/** The small drawings beside each line of an album's details. */
const glyphs = {
  date: 'M5 6h14v14H5zM5 10h14M9 4v4M15 4v4',
  disc: 'M21 12a9 9 0 1 1-18 0 9 9 0 0 1 18 0zM13.5 12a1.5 1.5 0 1 1-3 0 1.5 1.5 0 0 1 3 0z',
  media: 'M6 3h8l4 4v14H6zM14 3v4h4',
  listen: 'M4 15v-3a8 8 0 0 1 16 0v3M4 15h3v5H5a1 1 0 0 1-1-1zM20 15h-3v5h2a1 1 0 0 0 1-1z',
  wish: paths.Wishlist,
  note: 'M4 20l1-4L16 5l3 3L8 19zM14 7l3 3',
  buy: 'M5 8h14l-1 12H6zM9 8V6a3 3 0 0 1 6 0v2',
  away: 'M14 5h5v5M19 5l-8 8M11 7H5v12h12v-6',
  person: paths.Artists,
  albums: paths.Collection,
  new: paths.New,
  more: 'M12 5v14M5 12h14',
  undo: 'M9 14L4 9l5-5M4 9h11a5 5 0 0 1 0 10h-4',
  list: 'M9 6h11M9 12h11M9 18h11M4 6h.01M4 12h.01M4 18h.01',
  stop: 'M21 12a9 9 0 1 1-18 0 9 9 0 0 1 18 0zM5.6 5.6l12.8 12.8',
  open: 'M6 9l6 6 6-6',
  up: 'M12 20V5M6 11l6-6 6 6',
  star: 'M12 3l2.3 5.4 5.7.5-4.3 3.8 1.3 5.6-5-2.9-5 2.9 1.3-5.6L4 8.9l5.7-.5z',
  folder: 'M3 6h6l2 2h10v11H3z',
  next: 'M9 6l6 6-6 6',
  server: 'M4 5h16v6H4zM4 13h16v6H4zM8 8h.01M8 16h.01',
  warn: 'M12 4l9 16H3zM12 10v4M12 17v.5',
  scan: 'M20 11a8 8 0 1 0-2 6M20 5v6h-6',
  trash: 'M5 7h14M9 7V4h6v3M7 7l1 13h8l1-13',
  check: 'M5 12l5 5 9-10',
  clock: 'M21 12a9 9 0 1 1-18 0 9 9 0 0 1 18 0zM12 7v5l3 2',
  search: 'M11 4a7 7 0 1 0 0 14 7 7 0 0 0 0-14zM20 20l-4-4',
  close: 'M6 6l12 12M18 6L6 18',
  info: 'M21 12a9 9 0 1 1-18 0 9 9 0 0 1 18 0zM12 11v5M12 8v.01',
  question: 'M9.5 9a2.5 2.5 0 1 1 3.5 2.3c-.7.3-1 .9-1 1.7v.5M12 17v.5M21 12a9 9 0 1 1-18 0 9 9 0 0 1 18 0z',
  image: 'M4 5h16v14H4zM4 16l5-5 4 4 3-3 4 4M15 9h.01',
  ruler: 'M3 15L15 3l6 6L9 21zM7 11l2 2M10 8l2 2M13 5l2 2',
  mic: 'M12 3a3 3 0 0 1 3 3v5a3 3 0 0 1-6 0V6a3 3 0 0 1 3-3zM6 11a6 6 0 0 0 12 0M12 17v4',
  bell: 'M6 16V10a6 6 0 0 1 12 0v6l2 2H4zM10 21h4',
  rss: 'M5 19h.01M5 12a7 7 0 0 1 7 7M5 5a14 14 0 0 1 14 14',
  send: 'M4 12l16-8-6 16-3-6z',
  key: 'M15 9h.01M21 8a6 6 0 0 1-8.5 5.5L10 16H8v2H6v2H3v-3l7.5-7.5A6 6 0 1 1 21 8z',
  out: 'M10 4H5v16h5M15 8l4 4-4 4M19 12H9',
  status: 'M3 12h4l3-7 4 14 3-7h4',
  flag: 'M6 21V4M6 5h12l-3 4 3 4H6',
  tour: 'M4 8h16v3a2 2 0 0 0 0 4v3H4v-3a2 2 0 0 0 0-4zM14 8v10',
  web: 'M21 12a9 9 0 1 1-18 0 9 9 0 0 1 18 0zM3 12h18M12 3c3 3 3 15 0 18M12 3c-3 3-3 15 0 18',
}

export type GlyphName = keyof typeof glyphs

export function Glyph({ name }: { name: GlyphName }) {
  return (
    <svg className="glyph" viewBox="0 0 24 24" aria-hidden="true">
      <path d={glyphs[name]} />
    </svg>
  )
}
