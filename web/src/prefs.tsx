import type { Prefs } from './api'
import { Box, Switch } from './rows'

const TYPES = [
  ['album', 'Albums'],
  ['ep', 'EPs'],
  ['single', 'Singles'],
] as const
const EXTRAS = [
  ['compilation', 'Compilations'],
  ['soundtrack', 'Soundtracks'],
  ['remix', 'Remixes'],
  ['demo', 'Demos'],
  ['dj-mix', 'DJ mixes'],
  ['mixtape/street', 'Mixtapes'],
] as const

function Check({ label, on, set }: { label: string; on: boolean; set: (on: boolean) => void }) {
  return (
    <label className="switch">
      <input type="checkbox" role="switch" checked={on} onChange={(e) => set(e.target.checked)} />
      {label}
    </label>
  )
}

const toggle = (list: string[], item: string, on: boolean) =>
  on ? [...list, item] : list.filter((v) => v !== item)

/** A person's release settings, as they stand on the settings page. */
export function prefsBoxes({
  value,
  onChange,
}: {
  value: Prefs
  onChange: (patch: Partial<Prefs>) => void
}) {
  const type = ([key, label]: (typeof TYPES)[number]) => (
    <Switch
      key={key}
      icon="disc"
      label={label}
      on={value.types.includes(key)}
      set={(on) => onChange({ types: toggle(value.types, key, on) })}
    />
  )
  return {
    types: (
      <Box title="Release types">
        <ul>{TYPES.map(type)}</ul>
      </Box>
    ),
    recordings: (
      <Box title="Recordings">
        <ul>
          <Switch icon="mic" label="Studio" on={value.studio} set={(studio) => onChange({ studio })} />
          <Switch icon="mic" label="Live" on={value.live} set={(live) => onChange({ live })} />
        </ul>
      </Box>
    ),
    extras: (
      <Box title="Also include">
        <ul>
          {EXTRAS.map(([key, label]) => (
            <Switch
              key={key}
              icon="albums"
              label={label}
              on={value.extras.includes(key)}
              set={(on) => onChange({ extras: toggle(value.extras, key, on) })}
            />
          ))}
        </ul>
      </Box>
    ),
    news: (
      <Box title="New releases">
        <ul>
          <Switch icon="star" label="Follow" on={value.follow} set={(follow) => onChange({ follow })} />
          <Switch icon="bell" label="Notify" on={value.notify} set={(notify) => onChange({ notify })} />
        </ul>
        <ul>
          <Switch
            icon="up"
            label="Look for editions with more tracks"
            on={value.upgrades}
            set={(upgrades) => onChange({ upgrades })}
          />
        </ul>
      </Box>
    ),
  }
}

/** The release settings, used both for a person's defaults and for one artist. */
export function PrefsFields({
  value,
  onChange,
  followShown = false,
}: {
  value: Prefs
  onChange: (patch: Partial<Prefs>) => void
  /** Following is already chosen elsewhere on the page. */
  followShown?: boolean
}) {
  return (
    <>
      <fieldset>
        <legend>Release types</legend>
        {TYPES.map(([key, label]) => (
          <Check
            key={key}
            label={label}
            on={value.types.includes(key)}
            set={(on) => onChange({ types: toggle(value.types, key, on) })}
          />
        ))}
      </fieldset>
      <fieldset>
        <legend>Recordings</legend>
        <Check label="Studio" on={value.studio} set={(studio) => onChange({ studio })} />
        <Check label="Live" on={value.live} set={(live) => onChange({ live })} />
      </fieldset>
      <fieldset>
        <legend>Also include</legend>
        {EXTRAS.map(([key, label]) => (
          <Check
            key={key}
            label={label}
            on={value.extras.includes(key)}
            set={(on) => onChange({ extras: toggle(value.extras, key, on) })}
          />
        ))}
      </fieldset>
      <fieldset>
        <legend>New releases</legend>
        {!followShown && (
          <Check label="Follow" on={value.follow} set={(follow) => onChange({ follow })} />
        )}
        <Check label="Notify" on={value.notify} set={(notify) => onChange({ notify })} />
      </fieldset>
      <fieldset>
        <legend>Albums you own</legend>
        <Check
          label="Look for editions with more tracks"
          on={value.upgrades}
          set={(upgrades) => onChange({ upgrades })}
        />
      </fieldset>
    </>
  )
}
