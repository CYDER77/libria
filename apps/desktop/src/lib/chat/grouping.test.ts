import { describe, expect, it } from 'vitest'

import type { ConversationSummary } from '../api'
import { groupByDay } from './grouping'

/** A conversation last updated at `updatedAt` (local time). */
function updatedAt(id: string, when: Date): ConversationSummary {
  return { id, title: id, updatedAt: when.getTime(), state: 'idle' }
}

/** The ids of each group, in order. */
function ids(groups: ReturnType<typeof groupByDay>) {
  return groups.map(({ day, conversations }) => [day, conversations.map(({ id }) => id)])
}

// 1 December 2026, 15:30, local time.
const NOW = new Date(2026, 11, 1, 15, 30)

describe('grouping conversations by day', () => {
  it('puts each conversation under today, yesterday or earlier', () => {
    const conversations = [
      updatedAt('this afternoon', new Date(2026, 11, 1, 15, 0)),
      updatedAt('yesterday evening', new Date(2026, 10, 30, 22, 0)),
      updatedAt('last week', new Date(2026, 10, 24, 9, 0)),
    ]

    expect(ids(groupByDay(conversations, NOW))).toEqual([
      ['today', ['this afternoon']],
      ['yesterday', ['yesterday evening']],
      ['earlier', ['last week']],
    ])
  })

  it('keeps the order the worker listed them in, within each group', () => {
    const conversations = [
      updatedAt('b', new Date(2026, 11, 1, 14, 0)),
      updatedAt('a', new Date(2026, 11, 1, 9, 0)),
      updatedAt('d', new Date(2026, 9, 3)),
      updatedAt('c', new Date(2025, 0, 1)),
    ]

    expect(ids(groupByDay(conversations, NOW))).toEqual([
      ['today', ['b', 'a']],
      ['earlier', ['d', 'c']],
    ])
  })

  it('leaves out the days with no conversation', () => {
    expect(groupByDay([], NOW)).toEqual([])
  })

  it('cuts the days at local midnight', () => {
    const conversations = [
      updatedAt('just after midnight', new Date(2026, 11, 1, 0, 0, 0)),
      updatedAt('just before midnight', new Date(2026, 10, 30, 23, 59, 59)),
      updatedAt('start of yesterday', new Date(2026, 10, 30, 0, 0, 0)),
      updatedAt('end of the day before', new Date(2026, 10, 29, 23, 59, 59)),
    ]

    expect(ids(groupByDay(conversations, new Date(2026, 11, 1, 0, 0, 1)))).toEqual([
      ['today', ['just after midnight']],
      ['yesterday', ['just before midnight', 'start of yesterday']],
      ['earlier', ['end of the day before']],
    ])
  })

  it('counts yesterday by the calendar, across the turn of a month or a year', () => {
    const newYear = new Date(2027, 0, 1, 8, 0)
    const conversations = [updatedAt('new year’s eve', new Date(2026, 11, 31, 20, 0))]

    expect(ids(groupByDay(conversations, newYear))).toEqual([['yesterday', ['new year’s eve']]])
  })

  it('shows a conversation from a clock set ahead under today', () => {
    const conversations = [updatedAt('tomorrow', new Date(2026, 11, 2, 10, 0))]

    expect(ids(groupByDay(conversations, NOW))).toEqual([['today', ['tomorrow']]])
  })
})
