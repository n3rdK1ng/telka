import { expect, test } from 'bun:test'
import { clock, edit, moved } from '../src/format.ts'

test('clock shows hours only when there are some', () => {
  expect(clock(0)).toBe('0:00')
  expect(clock(83_000)).toBe('1:23')
  expect(clock(4_983_000)).toBe('1:23:03')
})

test('edit deletes and types only what differs', () => {
  expect(edit('', 'ahoj')).toEqual({ delete: 0, text: 'ahoj' })
  expect(edit('ahoj', 'aho')).toEqual({ delete: 1, text: '' })
  expect(edit('kuře', 'kůň')).toEqual({ delete: 3, text: 'ůň' })
  // One emoji is one press of the delete key.
  expect(edit('a🙂', 'a')).toEqual({ delete: 1, text: '' })
})

test('moved keeps the order of the others', () => {
  expect(moved(['a', 'b', 'c'], 'c', -1)).toEqual(['a', 'c', 'b'])
  expect(moved(['a', 'b', 'c'], 'a', 1)).toEqual(['b', 'a', 'c'])
})
