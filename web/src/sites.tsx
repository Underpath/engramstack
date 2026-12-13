import type { ReactNode } from 'react'
import { Glyph, type GlyphName } from './icons'

export const siteKey = (site: string) => site.toLowerCase().replace(/[^a-z]/g, '')

/** A pill that leads to another site, in that site's own colour. */
export function SiteLink({
  site,
  href,
  onClick,
  children,
}: {
  /** The site's name, which picks the colour. */
  site: string
  href: string
  onClick?: () => void
  children?: ReactNode
}) {
  return (
    <a
      className="chip"
      data-site={siteKey(site)}
      href={href}
      target="_blank"
      rel="noreferrer noopener"
      onClick={onClick}
    >
      {children ?? site}
    </a>
  )
}

/** Where a store link lands, when it is not the release itself. */
export const lands = { release: '', artist: ' (artist’s page)', search: ' (search)' }

/** A line that leads to another site, marked in that site's colour. */
export function SiteRow({
  site,
  href,
  icon = 'buy',
  children,
}: {
  site: string
  href: string
  /** What the mark shows: what the site is for. */
  icon?: GlyphName
  children: ReactNode
}) {
  return (
    <li>
      <a className="side-row away" href={href} target="_blank" rel="noreferrer noopener">
        <span className="mark" data-site={siteKey(site)}>
          <Glyph name={icon} />
        </span>
        <span className="side-name">{children}</span>
        <Glyph name="away" />
      </a>
    </li>
  )
}

/** The short form, for a box that lists several releases' stores side by side. */
export function StoreLink({ site, href, note }: { site: string; href: string; note?: string }) {
  return (
    <li>
      <a href={href} target="_blank" rel="noreferrer noopener">
        <span className="mark" data-site={siteKey(site)}>
          <Glyph name={site === 'MusicBrainz' ? 'disc' : 'buy'} />
        </span>
        <span>
          {site}
          {note && <small>{note}</small>}
        </span>
      </a>
    </li>
  )
}

/** The same places, said under a store's name. */
export const under = { release: undefined, artist: 'artist’s page', search: 'search' }
