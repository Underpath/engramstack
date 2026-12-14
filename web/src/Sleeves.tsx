import { useEffect, useState } from 'react'

// The wall of the signed-in app, for when there is no one's collection to show yet: drawn
// record sleeves in place of their covers.

/** Background, figure and detail, in the flat inks of a printed sleeve. */
const INKS = [
  ['#c8452f', '#f0e6d2', '#16181d'],
  ['#1d3f8f', '#e2a93b', '#f0e6d2'],
  ['#e2a93b', '#16181d', '#c8452f'],
  ['#2f6f5e', '#f0e6d2', '#e2a93b'],
  ['#f0e6d2', '#1d3f8f', '#c8452f'],
  ['#16181d', '#c8452f', '#f0e6d2'],
  ['#7a2f4f', '#e9a7a0', '#f0e6d2'],
  ['#8fb8c9', '#16181d', '#f0e6d2'],
]

const DESIGNS: ((b: string, c: string) => React.ReactNode)[] = [
  (b, c) => (
    <>
      <circle cx="62" cy="62" r="44" fill={b} />
      <path d="M10 14h38M10 22h24" stroke={c} strokeWidth="4" />
    </>
  ),
  (b, c) => (
    <>
      {[42, 33, 24, 15].map((r) => (
        <circle key={r} cx="50" cy="50" r={r} fill="none" stroke={b} strokeWidth="3" />
      ))}
      <circle cx="50" cy="50" r="6" fill={c} />
    </>
  ),
  (b, c) => (
    <>
      {[52, 64, 76, 88].map((y, i) => (
        <rect key={y} y={y} width="100" height={3 + i * 2} fill={b} />
      ))}
      <circle cx="28" cy="27" r="13" fill={c} />
    </>
  ),
  (b, c) => (
    <>
      <path d="M0 100 100 0v100z" fill={b} />
      <circle cx="30" cy="30" r="14" fill={c} />
    </>
  ),
  (b, c) => (
    <>
      <path d="M0 100V20a80 80 0 0 1 80 80z" fill={b} />
      <path d="M0 100V58a42 42 0 0 1 42 42z" fill={c} />
    </>
  ),
  (b, c) => (
    <>
      <path d="M16 100V46h14v54zM43 100V18h14v82zM70 100V62h14v38z" fill={b} />
      <path d="M70 14h14v14H70z" fill={c} />
    </>
  ),
  (b, c) => (
    <>
      <path d="M12 50a38 38 0 0 1 76 0z" fill={b} />
      <path d="M12 54a38 38 0 0 0 76 0z" fill={c} />
    </>
  ),
  (b, c) => (
    <>
      {[36, 54, 72].map((y) => (
        <path key={y} d={`M0 ${y}q25-22 50 0t50 0`} fill="none" stroke={b} strokeWidth="7" />
      ))}
      <path d="M60 86h28" stroke={c} strokeWidth="5" />
    </>
  ),
  (b, c) => (
    <>
      <path d="M22 22h56v56H22z" fill={b} />
      <path d="M36 36h56v56H36z" fill="none" stroke={c} strokeWidth="3" />
    </>
  ),
]

/** Fixed for the visit, so that resizing the window doesn't reshuffle the wall. */
const SEED = Math.floor(Math.random() * 2 ** 31)

/** A random number generator that gives the same run every time from the same seed. */
function randomFrom(seed: number) {
  let n = (seed % 2147483646) + 1
  return () => (n = (n * 48271) % 2147483647) / 2147483647
}

/** The places already filled that are close enough to look like a cluster. */
const NEAR = [
  [-1, 0],
  [-2, 0],
  [-1, -1],
  [0, -1],
  [1, -1],
  [0, -2],
]

/** A design and inks for each place, neither repeating close by. */
function shuffle(columns: number, rows: number) {
  const random = randomFrom(SEED)
  const wall: { design: number; inks: number }[] = []
  for (let i = 0; i < columns * rows; i++) {
    const near = NEAR.flatMap(([x, y]) => {
      const column = (i % columns) + x
      const row = Math.floor(i / columns) + y
      return column >= 0 && column < columns && row >= 0 ? [wall[row * columns + column]] : []
    })
    const pick = (choices: number, taken: number[]) => {
      const free = [...Array(choices).keys()].filter((c) => !taken.includes(c))
      return free[Math.floor(random() * free.length)]
    }
    wall.push({
      design: pick(
        DESIGNS.length,
        near.map((s) => s.design),
      ),
      inks: pick(
        INKS.length,
        near.map((s) => s.inks),
      ),
    })
  }
  return wall
}

const GAP = 10
const SMALLEST = 150

/** How many sleeves fill the window: square, at least SMALLEST across. */
function fit() {
  const columns = Math.max(2, Math.floor((window.innerWidth - GAP) / (SMALLEST + GAP)))
  const size = (window.innerWidth - GAP * (columns + 1)) / columns
  return { columns, rows: Math.ceil(window.innerHeight / (size + GAP)) }
}

export function Sleeves() {
  const [{ columns, rows }, setFit] = useState(fit)
  useEffect(() => {
    const onResize = () => setFit(fit())
    window.addEventListener('resize', onResize)
    return () => window.removeEventListener('resize', onResize)
  }, [])
  return (
    <div className="wall sleeves" aria-hidden>
      <div style={{ gridTemplateColumns: `repeat(${columns}, 1fr)` }}>
        {shuffle(columns, rows).map(({ design, inks }, i) => {
          const [a, b, c] = INKS[inks]
          return (
            <svg key={i} viewBox="0 0 100 100">
              <rect width="100" height="100" fill={a} />
              {DESIGNS[design](b, c)}
            </svg>
          )
        })}
      </div>
    </div>
  )
}
