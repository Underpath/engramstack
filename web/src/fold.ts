/** Text as it is compared when filtering: no case, no accents, so "pinata" finds "Piñata". */
export const fold = (text: string) => text.normalize('NFD').replace(/\p{M}/gu, '').toLowerCase()

const words = (text: string) =>
  fold(text)
    .replace(/[^\p{L}\p{N}]+/gu, ' ')
    .trim()
    .split(' ')
    .filter(Boolean)

/** Whether two words are within `most` edits of each other. */
function near(a: string, b: string, most: number) {
  if (Math.abs(a.length - b.length) > most) return false
  let row = Array.from({ length: b.length + 1 }, (_, i) => i)
  for (let i = 1; i <= a.length; i++) {
    const next = [i]
    for (let j = 1; j <= b.length; j++) {
      next[j] = Math.min(row[j] + 1, next[j - 1] + 1, row[j - 1] + (a[i - 1] === b[j - 1] ? 0 : 1))
    }
    row = next
  }
  return row[b.length] <= most
}

/**
 * Whether every word searched for is in the text, as written or within a letter or two of a word
 * (a slip of the keys), ignoring case, accents and punctuation. Matches the server's search.
 */
export function loosely(text: string, search: string) {
  const have = words(text)
  const joined = have.join(' ')
  return words(search).every(
    (w) =>
      joined.includes(w) ||
      (w.length >= 4 && have.some((h) => near(w, h, w.length >= 7 ? 2 : 1))),
  )
}

/** Where `search` is in `text` as written, but for accents and case, to pick it out. */
export function foldedRange(text: string, search: string): [number, number] | null {
  const want = fold(search)
  if (!want) return null
  let folded = ''
  const starts: number[] = []
  const ends: number[] = []
  let at = 0
  for (const ch of text) {
    const f = fold(ch)
    for (let i = 0; i < f.length; i++) {
      starts.push(at)
      ends.push(at + ch.length)
    }
    folded += f
    at += ch.length
  }
  const found = folded.indexOf(want)
  return found < 0 ? null : [starts[found], ends[found + want.length - 1]]
}
