type HighlightApi = {
  Highlight?: new (...ranges: Range[]) => unknown
  CSS: { highlights?: Map<string, unknown> }
}

export function highlightConversationMatch(scroller: HTMLElement, query: string, occurrence: number) {
  const { Highlight, CSS } = window as unknown as HighlightApi
  let centered = false
  const draw = () => {
    CSS.highlights?.delete('conversation-hit')
    const root = scroller.querySelector('[data-conversation-hit] [data-message-shell]')
    if (!root || !Highlight || !CSS.highlights) return
    const walker = document.createTreeWalker(root, NodeFilter.SHOW_TEXT)
    const parts: { node: Node; start: number; end: number }[] = []
    let text = ''
    while (walker.nextNode()) {
      const node = walker.currentNode
      if (node.parentElement?.closest('button, .material-symbols-outlined, [aria-hidden="true"]')) continue
      const start = text.length
      text += node.nodeValue ?? ''
      parts.push({ node, start, end: text.length })
    }
    const needle = query.toLowerCase()
    const haystack = text.toLowerCase()
    let start = haystack.indexOf(needle)
    for (let i = 0; i < occurrence && start >= 0; i++) start = haystack.indexOf(needle, start + needle.length)
    if (start < 0) return
    const end = start + needle.length
    const first = parts.find(p => p.end > start)
    const last = parts.find(p => p.end >= end)
    if (!first || !last) return
    const range = new Range()
    range.setStart(first.node, start - first.start)
    range.setEnd(last.node, end - last.start)
    CSS.highlights.set('conversation-hit', new Highlight(range))
    if (!centered) {
      centered = true
      const box = range.getBoundingClientRect()
      scroller.scrollTop += box.top - scroller.getBoundingClientRect().top - scroller.clientHeight / 2 + box.height / 2
    }
  }
  let frame = requestAnimationFrame(draw)
  const observer = new MutationObserver(() => {
    cancelAnimationFrame(frame)
    frame = requestAnimationFrame(draw)
  })
  observer.observe(scroller, { childList: true, characterData: true, subtree: true })
  return () => {
    observer.disconnect()
    cancelAnimationFrame(frame)
    CSS.highlights?.delete('conversation-hit')
  }
}
