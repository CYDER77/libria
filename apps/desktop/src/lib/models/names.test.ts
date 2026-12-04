import { describe, expect, it } from 'vitest'

import { choiceName } from './names'

describe('the name a model of the catalogue is shown by', () => {
  it('is its file name for a GGUF file', () => {
    expect(
      choiceName('Qwen/Qwen2.5-0.5B-Instruct-GGUF', {
        format: 'gguf',
        name: 'qwen2.5-0.5b-instruct-q4_k_m.gguf',
      }),
    ).toBe('qwen2.5-0.5b-instruct-q4_k_m.gguf')
  })

  it('is its repository own name for a safetensors model, made of several files', () => {
    expect(
      choiceName('Qwen/Qwen2.5-0.5B-Instruct', {
        format: 'safetensors',
        name: 'model-00001-of-00002.safetensors',
      }),
    ).toBe('Qwen2.5-0.5B-Instruct')
  })
})
