// The keyboard shortcuts of the window. Apple systems use the Command key
// where the others use Control.

/** The keys of a keyboard event that a shortcut looks at. */
export type PressedKeys = Pick<KeyboardEvent, 'key' | 'ctrlKey' | 'metaKey' | 'altKey' | 'shiftKey'>

/** Whether the system, read from the webview's `userAgent`, is one of Apple's. */
export function isApple(userAgent: string): boolean {
  return /Mac|iPhone|iPad/.test(userAgent)
}

/** Whether `keys` ask for a new conversation: Ctrl+N, or Command+N on `apple` systems. */
export function isNewConversationShortcut(keys: PressedKeys, apple: boolean): boolean {
  const command = apple ? keys.metaKey && !keys.ctrlKey : keys.ctrlKey && !keys.metaKey
  // With Caps Lock on, the key comes as "N".
  return command && !keys.altKey && !keys.shiftKey && keys.key.toLowerCase() === 'n'
}
