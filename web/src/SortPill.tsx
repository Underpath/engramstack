/** The orders of the collection and the wishlist. */
export const albumSorts = [
  ['artist', 'Artist'],
  ['title', 'Title'],
  ['year', 'Newest release'],
  ['added', 'Recently added'],
] as const

/** The "Sort by" control at the top of a page. */
export function SortPill({
  options,
  value,
  onChange,
  label = 'Sort by',
}: {
  options: readonly (readonly [string, string])[]
  value: string
  onChange: (sort: string) => void
  label?: string
}) {
  return (
    <label className="pill sort">
      <span>{label}</span>
      <select value={value} onChange={(e) => onChange(e.target.value)}>
        {options.map(([key, name]) => (
          <option key={key} value={key}>
            {name}
          </option>
        ))}
      </select>
      <svg viewBox="0 0 12 12" aria-hidden="true">
        <path d="M2.5 4.5 6 8l3.5-3.5" />
      </svg>
    </label>
  )
}
