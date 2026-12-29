/** 83000 as "1:23", 4983000 as "1:23:03". */
export function clock(milliseconds: number) {
  const seconds = Math.floor(milliseconds / 1000)
  const two = (number: number) => String(number).padStart(2, '0')
  const [h, m, s] = [Math.floor(seconds / 3600), Math.floor(seconds / 60) % 60, seconds % 60]
  return h ? `${h}:${two(m)}:${two(s)}` : `${m}:${two(s)}`
}

/** How to get from one text to the other by deleting at the end and typing. */
export function edit(from: string, to: string) {
  const [before, after] = [[...from], [...to]]
  let same = 0
  while (same < before.length && before[same] === after[same]) same++
  return { delete: before.length - same, text: after.slice(same).join('') }
}

/** The list with `item` moved by that many places. */
export function moved<T>(list: T[], item: T, by: number) {
  const others = list.filter((other) => other !== item)
  others.splice(list.indexOf(item) + by, 0, item)
  return others
}
