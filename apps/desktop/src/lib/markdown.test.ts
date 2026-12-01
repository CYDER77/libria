import { describe, expect, it } from 'vitest'

import { isWebLink, renderMarkdown, sanitize } from './markdown'

const labels = { copy: 'Copy' }

/** Parses `html` the way the page will, to query it. */
function parse(html: string): DocumentFragment {
  const template = document.createElement('template')
  template.innerHTML = html
  return template.content
}

function rendered(source: string): DocumentFragment {
  return parse(renderMarkdown(source, labels))
}

describe('renderMarkdown', () => {
  it('renders the usual Markdown', () => {
    const html = rendered('# Title\n\nSome *emphasis* and `code`.\n\n- one\n- two')

    expect(html.querySelector('h1')?.textContent).toBe('Title')
    expect(html.querySelector('em')?.textContent).toBe('emphasis')
    expect(html.querySelector('p code')?.textContent).toBe('code')
    expect(html.querySelectorAll('li')).toHaveLength(2)
  })

  it('keeps a line break inside a paragraph', () => {
    expect(rendered('first line\nsecond line').querySelector('br')).not.toBeNull()
  })

  it('shows a script tag written by the model as text, never as an element', () => {
    const html = rendered('Look: <script>window.pwned = true</script>')

    expect(html.querySelector('script')).toBeNull()
    expect(html.textContent).toContain('<script>window.pwned = true</script>')
  })

  it('drops event handlers hidden in raw HTML', () => {
    const html = rendered('<img src="x" onerror="window.pwned = true">')

    expect(html.querySelector('[onerror]')).toBeNull()
    expect(html.querySelector('img')).toBeNull()
  })

  it('does not turn a javascript: destination into a link', () => {
    const html = rendered('[click me](javascript:alert(1))')

    expect(html.querySelector('a')).toBeNull()
  })

  it('does not load images, which would contact a remote server', () => {
    const html = rendered('![tracker](https://example.com/pixel.png)')

    expect(html.querySelector('img')).toBeNull()
  })

  it('keeps web links, written or bare', () => {
    const html = rendered('[docs](https://example.com/docs) and https://example.org')

    const hrefs = [...html.querySelectorAll('a')].map((a) => a.getAttribute('href'))
    expect(hrefs).toEqual(['https://example.com/docs', 'https://example.org'])
  })

  it('frames a fenced code block with its language and a copy button', () => {
    const html = rendered('```html\n<b>bold</b>\n```')

    const block = html.querySelector('.code-block')
    expect(block?.querySelector('.code-lang')?.textContent).toBe('html')
    expect(block?.querySelector('button[data-copy]')?.textContent).toBe('Copy')
    expect(block?.querySelector('pre code')?.textContent).toBe('<b>bold</b>\n')
    expect(block?.querySelector('b')).toBeNull()
  })

  it('lets a wide code block be scrolled from the keyboard', () => {
    const html = rendered('```\nlet x = 1;\n```')

    expect(html.querySelector('pre')?.getAttribute('tabindex')).toBe('0')
  })

  it('frames an indented code block too', () => {
    const html = rendered('Code:\n\n    let x = 1;\n')

    expect(html.querySelector('.code-block pre code')?.textContent).toBe('let x = 1;\n')
    expect(html.querySelector('.code-block button[data-copy]')).not.toBeNull()
  })
})

describe('sanitize', () => {
  // The second barrier, tested on its own with hostile HTML.
  it.each([
    ['a script', '<p>hi</p><script>window.pwned = true</script>', 'script'],
    ['an event handler', '<img src=x onerror="window.pwned = true">', '[onerror]'],
    ['a javascript: link', '<a href="javascript:alert(1)">x</a>', 'a[href^="javascript"]'],
    ['an image', '<img src="https://example.com/pixel.png">', 'img'],
    ['a style sheet', '<style>body { background: url(https://example.com) }</style>', 'style'],
    ['a style attribute', '<p style="background: url(https://example.com)">x</p>', '[style]'],
    ['an iframe', '<iframe src="https://example.com"></iframe>', 'iframe'],
    ['an SVG', '<svg><a href="https://example.com"><text>x</text></a></svg>', 'svg'],
  ])('removes %s', (_, dirty, selector) => {
    expect(parse(sanitize(dirty)).querySelector(selector)).toBeNull()
  })

  it('keeps the copy button of code blocks', () => {
    const html = parse(sanitize('<button type="button" data-copy>Copy</button>'))

    expect(html.querySelector('button[type="button"][data-copy]')).not.toBeNull()
  })
})

describe('isWebLink', () => {
  it.each([
    ['https://example.com/a?b#c', true],
    ['http://example.com', true],
    ['mailto:someone@example.com', false],
    ['file:///etc/passwd', false],
    ['relative/page', false],
    ['/absolute/page', false],
    ['', false],
  ])('%s → %s', (href, expected) => {
    expect(isWebLink(href)).toBe(expected)
  })
})
