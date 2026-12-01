// How the list of conversations is cut into days. The worker lists them,
// the most recently updated first; this only sorts them into the day they
// last changed, in the user's own time zone.

import type { ConversationSummary } from '../api'

/** A heading of the list of conversations. */
export type Day = 'today' | 'yesterday' | 'earlier'

/** The conversations last updated on one `day`, in the order they were listed. */
export interface DayGroup {
  day: Day
  conversations: ConversationSummary[]
}

/** The start of the calendar day of `date`, `daysBefore` days earlier, in local time. */
function startOfDay(date: Date, daysBefore = 0): number {
  // Built from the calendar rather than by subtracting 24 hours, so that a
  // day of 23 or 25 hours (a change of daylight saving time) still counts
  // as one day.
  return new Date(date.getFullYear(), date.getMonth(), date.getDate() - daysBefore).getTime()
}

/**
 * Sorts `conversations` into today, yesterday and earlier, as seen at
 * `now`, keeping their order within each day. Days with no conversation
 * are left out. A conversation updated after `now` (a clock set ahead)
 * counts as today.
 */
export function groupByDay(
  conversations: readonly ConversationSummary[],
  now: Date,
): DayGroup[] {
  const today = startOfDay(now)
  const yesterday = startOfDay(now, 1)
  const groups: DayGroup[] = [
    { day: 'today', conversations: [] },
    { day: 'yesterday', conversations: [] },
    { day: 'earlier', conversations: [] },
  ]
  for (const conversation of conversations) {
    const index = conversation.updatedAt >= today ? 0 : conversation.updatedAt >= yesterday ? 1 : 2
    groups[index].conversations.push(conversation)
  }
  return groups.filter((group) => group.conversations.length > 0)
}
