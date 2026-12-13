/** Text as it is compared when filtering: no case, no accents, so "pinata" finds "Piñata". */
export const fold = (text: string) => text.normalize('NFD').replace(/\p{M}/gu, '').toLowerCase()
