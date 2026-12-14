import { useRef, useState, type CSSProperties } from 'react'
import { type Library, type Matching } from './api'
import { isScanning, useLibraries, useMatching } from './queries'
import { useDismiss } from './ui'

type Job = {
  key: string
  title: string
  detail: string
  /** From 0 to 1, when there is something to count. */
  done?: number
  problem?: string
}

function scanJob(l: Library): Job {
  const scan = l.scan!
  const job = { key: `scan-${l.id}` }
  if (scan.status === 'queued') return { ...job, title: `Waiting to scan ${l.name}`, detail: '' }
  if (scan.files_seen === 0)
    return { ...job, title: `Looking through ${l.name}`, detail: 'Finding files…' }
  return {
    ...job,
    title: `Scanning ${l.name}`,
    detail: `${scan.files_checked.toLocaleString()} of ${scan.files_seen.toLocaleString()} files`,
    done: scan.files_checked / scan.files_seen,
  }
}

function matchingJob(m: Matching): Job {
  const settled = m.matched + m.review + m.unmatched + m.rejected
  const total = settled + m.pending
  return {
    key: 'matching',
    title: 'Matching with MusicBrainz',
    detail: `${settled.toLocaleString()} of ${total.toLocaleString()} albums`,
    done: settled / total,
    problem: m.problem ?? undefined,
  }
}

const percent = (done: number) => `${Math.floor(done * 100)}%`

/** What the app is busy with, in the top bar. Nothing is shown when it is idle. */
export function ScanStatus() {
  const libraries = useLibraries()
  const matching = useMatching()
  const [open, setOpen] = useState(false)
  const box = useRef<HTMLDivElement>(null)
  useDismiss(open, box, () => setOpen(false))

  // Running scans first: the button speaks for the job at the top.
  const scans = (libraries.data?.filter(isScanning) ?? []).sort(
    (a, b) => Number(b.scan!.status === 'running') - Number(a.scan!.status === 'running'),
  )
  const jobs = scans.map(scanJob)
  const m = matching.data
  if (m?.enabled && m.pending > 0) jobs.push(matchingJob(m))
  const first = jobs[0]
  if (!first) return null

  const short =
    first.done !== undefined ? percent(first.done) : scans.length > 0 ? 'Scanning' : 'Matching'
  return (
    <div className="scan-status" ref={box}>
      <button
        type="button"
        aria-expanded={open}
        aria-label={`${first.title}: ${short}`}
        onClick={() => setOpen(!open)}
      >
        <span
          className={first.done === undefined ? 'ring unknown' : 'ring'}
          style={{ '--done': first.done ?? 0.3 } as CSSProperties}
        />
        <span className="num">{short}</span>
      </button>
      {open && (
        <div className="scan-panel">
          {jobs.map((job) => (
            <section key={job.key}>
              <strong>{job.title}</strong>
              {job.detail && <span className="quiet num">{job.detail}</span>}
              <div
                className={job.done === undefined ? 'progress unknown' : 'progress'}
                role="progressbar"
                aria-label={job.title}
                aria-valuenow={job.done === undefined ? undefined : Math.floor(job.done * 100)}
              >
                <i style={{ width: job.done === undefined ? undefined : percent(job.done) }} />
              </div>
              {job.problem && <p className="notice">{job.problem}</p>}
            </section>
          ))}
        </div>
      )}
    </div>
  )
}
