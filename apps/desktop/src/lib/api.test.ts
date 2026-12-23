import { describe, expect, it, vi } from 'vitest'
import { errorCode, failureOf, loadFailureOf } from './api'

describe('errorCode', () => {
  it('is the code a command rejected with, alone or with what goes with it', () => {
    expect(errorCode('damaged_file')).toBe('damaged_file')
    expect(errorCode({ code: 'not_enough_memory', neededBytes: 9_000 })).toBe('not_enough_memory')
  })

  it('is internal for anything else, which is logged', () => {
    const logged = vi.spyOn(console, 'error').mockImplementation(() => {})

    for (const rejection of [new Error('no IPC'), null, 'not a code', { code: 'not a code' }]) {
      expect(errorCode(rejection)).toBe('internal')
    }
    expect(logged).toHaveBeenCalledTimes(4)
    logged.mockRestore()
  })
})

describe('failureOf', () => {
  it('keeps what the worker told of a model it refused', () => {
    const refused = {
      code: 'not_enough_memory',
      name: null,
      neededBytes: 9_000,
      availableBytes: 4_000,
      details: 'llama.cpp said so',
    }

    expect(failureOf(refused)).toEqual(refused)
  })

  it('is the code alone for the commands that reject with one', () => {
    expect(failureOf('offline')).toEqual({
      code: 'offline',
      name: null,
      neededBytes: null,
      availableBytes: null,
      details: null,
    })
  })
})

describe('loadFailureOf', () => {
  it('says whether the model loaded before still is, which only the worker knows', () => {
    expect(loadFailureOf({ code: 'damaged_file', modelKept: true }).modelKept).toBe(true)
    expect(loadFailureOf({ code: 'damaged_file', modelKept: false }).modelKept).toBe(false)
    expect(loadFailureOf('damaged_file').modelKept).toBe(false)
  })
})
