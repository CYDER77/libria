// What the model loaded makes of the user's choice of how it thinks.

import type { ReasoningEffort, ThinkingChoice, ThinkingControls } from '../api'

/** What may help a model that stopped before its first word: to think, or to think harder. */
export type ThinkingAdvice = 'think' | 'harder'

/** From the easiest to the hardest. */
const EFFORTS: ReasoningEffort[] = ['low', 'medium', 'high']

/** Whether the model thinks: it may not obey when it is told not to. */
export function thinks(choice: ThinkingChoice, controls: ThinkingControls): boolean {
  return choice.enabled || !controls.canBeTurnedOff
}

/**
 * The effort the model is asked for, as the domain's `nearest_among` finds it:
 * the hardest it knows up to the one chosen, or its easiest. Undefined when it
 * knows none.
 */
export function effortAsked(
  choice: ThinkingChoice,
  { efforts }: ThinkingControls,
): ReasoningEffort | undefined {
  const chosen = EFFORTS.indexOf(choice.effort)
  return efforts.findLast((effort) => EFFORTS.indexOf(effort) <= chosen) ?? efforts[0]
}

/** What to change in `choice` when the model answers nothing; null when there is nothing. */
export function adviceFor(
  choice: ThinkingChoice,
  controls: ThinkingControls,
): ThinkingAdvice | null {
  if (!thinks(choice, controls)) {
    return 'think'
  }
  return effortAsked(choice, controls) === controls.efforts.at(-1) ? null : 'harder'
}
