// Enhanced fork (Phase 11.1.1), CI only: what the install dialog's 「复制」
// button copies, read from the real panel in headless Chrome (DevTools
// protocol, Node's built-in WebSocket; no packages). The end-to-end test runs
// exactly that text.
//
//   node custom-panel-command.mjs CHROME_PORT HUB_URL COOKIE NODE_NAME EDITION [SOURCE]
//
// EDITION is the tab's label (Linux, Linux 增强版, Windows); SOURCE, for the
// 增强版 tab, the start of a 下载来源 label (Hub, GitHub). Prints the copied
// text; fails if it differs from the command the dialog shows.
const [port, hub, cookie, nodeName, edition, source] = process.argv.slice(2)
const targets = await (await fetch(`http://127.0.0.1:${port}/json/list`)).json()
const ws = new WebSocket(targets.find((t) => t.type === "page").webSocketDebuggerUrl)
await new Promise((r) => ws.addEventListener("open", r))
let id = 0
const waiting = new Map()
ws.addEventListener("message", (e) => {
  const m = JSON.parse(e.data)
  if (m.id && waiting.has(m.id)) { waiting.get(m.id)(m); waiting.delete(m.id) }
})
const send = (method, params = {}) => new Promise((r) => { const i = ++id; waiting.set(i, r); ws.send(JSON.stringify({ id: i, method, params })) })
const run = async (expression) => {
  const r = await send("Runtime.evaluate", { expression, awaitPromise: true, returnByValue: true })
  if (r.result?.exceptionDetails) throw new Error(JSON.stringify(r.result.exceptionDetails))
  return r.result?.result?.value
}
const until = async (what, expression, seconds = 20) => {
  for (let i = 0; i < seconds * 4; i++) {
    if (await run(expression)) return
    await new Promise((r) => setTimeout(r, 250))
  }
  throw new Error(`timed out: ${what}`)
}

await send("Page.enable")
await send("Network.enable")
const u = new URL(hub)
await send("Network.setCookie", { name: "monitor_session", value: cookie, domain: u.hostname, path: "/" })
// What 复制 hands the clipboard, by either of the panel's two paths.
await send("Page.addScriptToEvaluateOnNewDocument", {
  source: `window.__copied = null;
    try { Object.defineProperty(navigator, "clipboard", { value: { writeText: (t) => { window.__copied = t; return Promise.resolve() } } }) } catch {}
    document.addEventListener("copy", (e) => setTimeout(() => { if (window.__copied === null) window.__copied = e.clipboardData?.getData("text/plain") ?? null }), true);`,
})
await send("Page.navigate", { url: `${hub}/admin/nodes` })
const button = (scope, text, exact = false) => `[...${scope}.querySelectorAll("button")].find((b) => ${exact
  ? `b.textContent.trim() === ${JSON.stringify(text)}` : `b.textContent.trim().startsWith(${JSON.stringify(text)})`})`
const n = JSON.stringify(nodeName)
await until("the node list", `!!document.querySelector('button[aria-label="安装 Agent"]')`)
await run(`(() => { const b = [...document.querySelectorAll('button[aria-label="安装 Agent"]')].find((b) => { let e = b
  for (let i = 0; i < 10 && e; i++) { e = e.parentElement; if (e && e.querySelectorAll('button[aria-label="安装 Agent"]').length === 1 && e.textContent.includes(${n})) return true }
  return false }); b.click() })()`)
await until("the dialog", `!!document.querySelector('[role=dialog] [role=group][aria-label="版本"]')`)
await run(`[...document.querySelectorAll('[role=dialog] [role=group][aria-label="版本"] button')].find((b) => b.textContent === ${JSON.stringify(edition)}).click()`)
if (source) {
  await until("the sources", `!!document.querySelector('[role=dialog] [role=group][aria-label="下载来源"]')`)
  await run(`${button(`document.querySelector('[role=dialog] [role=group][aria-label="下载来源"]')`, source)}.click()`)
}
// The tab's own command, not the one shown before the click: 增强版 fetches its bootstrap.
const mark = JSON.stringify(edition === "Linux 增强版" ? "/agent/custom/bootstrap.sh" : edition === "Linux" ? "/install.sh |" : "install.ps1")
const pre = `document.querySelector("[role=dialog] pre")?.textContent ?? ""`
await until("the command", `(${pre}).includes(${mark}) && (${source ? `(${pre}).includes(" source=" + ${JSON.stringify(source.toLowerCase())})` : "true"})`)
const shown = await run(`document.querySelector("[role=dialog] pre").textContent`)
// The dialog's primary button, not 「复制参数」 of the collapsed independent method.
await run(`${button(`document.querySelector("[role=dialog]")`, "复制", true)}.click()`)
await until("the copy", "window.__copied !== null")
const copied = await run("window.__copied")
ws.close()
if (copied !== shown) {
  console.error(`the copied text differs from the command shown:\n${copied}\n---\n${shown}`)
  process.exit(1)
}
console.log(copied)
