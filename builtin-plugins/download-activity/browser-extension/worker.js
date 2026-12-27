// Only active downloads and explicit state changes. No URLs, cookies or browsing data.
const endpoint = 'http://127.0.0.1:47235/activities/downloads'
const source = /\bEdg\//.test(navigator.userAgent) ? 'edge' : 'chrome'
const changed = new Set()
let timer, busy = false

function refresh(delta) {
  if (delta && Number.isInteger(delta.id)) changed.add(delta.id)
  if (busy) return
  clearTimeout(timer)
  timer = setTimeout(sync, 55)
}

function describe(item) {
  const state = item.state === 'interrupted'
    ? (item.error === 'USER_CANCELED' ? 'cancelled' : 'error')
    : item.state === 'complete' ? 'complete' : item.paused ? 'paused' : 'running'
  return {
    id: String(item.id), startedAt: item.startTime,
    name: item.filename.split(/[\\/]/).pop(), path: item.filename,
    state, fresh: state === 'complete' || state === 'error',
    received: Math.max(0, item.bytesReceived),
    total: Math.max(0, item.totalBytes)
  }
}

async function sync() {
  busy = true
  const updates = [...changed]
  changed.clear()
  let ongoing = false
  try {
    const rows = await chrome.downloads.search({state: 'in_progress'})
    const active = new Set(rows.map(item => item.id))
    for (const id of updates) {
      if (active.has(id)) continue
      const [item] = await chrome.downloads.search({id})
      if (item) rows.push(item)
    }
    const tasks = rows.filter(item => !item.incognito && item.filename).map(describe)
    ongoing = rows.some(item => !item.incognito && item.state === 'in_progress')
    if (tasks.length) {
      await fetch(endpoint, {
        method: 'POST', redirect: 'error', credentials: 'omit', signal: AbortSignal.timeout(1400),
        headers: {'Content-Type': 'application/json'},
        body: JSON.stringify({source, provider: 'extension', tasks})
      })
    }
  } catch {
    // Ciallo can be closed. Do not replay old completions on the next launch.
  } finally {
    busy = false
    if (changed.size) refresh()
    else if (ongoing) timer = setTimeout(sync, 450)
  }
}

chrome.downloads.onCreated.addListener(refresh)
chrome.downloads.onChanged.addListener(delta => {
  if (delta.state || delta.paused || delta.filename || delta.error) refresh(delta)
})
chrome.runtime.onStartup.addListener(() => refresh())
chrome.runtime.onInstalled.addListener(() => refresh())
