const $ = id => document.getElementById(id)
const names = name => String(name).toLowerCase().replace(/(^|_)\w/g, part => part.replace('_',' ').toUpperCase())
const round = $('round')
const opponent = $('opponent')
const seed = $('seed')
let catalog
let setup
let prep
let selected
let actions = []
let busy = false

function element(tag, text, className) {
  const el = document.createElement(tag)
  if (text !== undefined) el.textContent = text
  if (className) el.className = className
  return el
}

async function request(path, body) {
  const options = body === undefined ? undefined : { method: 'POST', headers: { 'Content-Type': 'application/json' }, body: JSON.stringify(body) }
  const response = await fetch(path, options)
  const data = await response.json()
  if (!response.ok) throw new Error(data.error)
  return data
}

const input = () => ({ id: round.value, opponent: opponent.value, seed: Number(seed.value), actions })

async function task(work, message = '') {
  if (busy) return
  busy = true
  $('status').textContent = message
  $('workspace').setAttribute('aria-busy','true')
  try {
    await work()
    $('status').textContent = ''
  } catch (error) {
    $('status').textContent = error.message
  } finally {
    busy = false
    $('workspace').setAttribute('aria-busy','false')
    if (prep) render()
  }
}

function option(text, value) {
  const node = element('option', text)
  node.value = value
  return node
}

async function loadCatalog(preferred) {
  catalog = await request('/api/catalog')
  const previousOpponent = opponent.value
  const defaults = [
    option('Original opponent', 'recorded'),
    option('My original board', 'self')
  ]
  const community = element('optgroup')
  community.label = 'Official community bots'
  catalog.bots.forEach(bot => community.append(option(names(bot.name) + ' · ' + bot.elo + ' Elo', bot.id)))
  const mirrors = element('optgroup')
  mirrors.label = 'My other replay boards'
  for (const item of catalog.rounds.filter(item => !item.id.startsWith('starter-'))) {
    mirrors.append(option(item.label + ' · Stage ' + item.stage, 'mirror:' + item.id))
  }
  opponent.replaceChildren(...defaults, community, mirrors)
  if ([...opponent.options].some(o => o.value === previousOpponent)) opponent.value = previousOpponent
  round.replaceChildren()
  let group
  for (const item of catalog.rounds) {
    if (!group || group.label !== item.label) {
      group = element('optgroup')
      group.label = item.label
      round.append(group)
    }
    group.append(option('Stage ' + item.stage + ' · ' + item.opponent + (item.original === 'DEFEAT' ? ' · loss' : ''), item.id))
  }
  const firstStage22 = catalog.rounds.find(item => item.stage === 22 && item.original === 'DEFEAT')
  if (preferred || firstStage22) round.value = preferred ?? firstStage22.id
  if (!round.value) throw new Error('Import a .colreplay file to choose your first practice round.')
  await loadSetup()
}

async function loadSetup() {
  setup = await request('/api/setup?' + new URLSearchParams({ id: round.value, opponent: opponent.value }))
  await resetBoard()
  $('workspace').hidden = false
}

async function resetBoard() {
  prep = await request('/api/preview', { ...input(), actions: [] })
  actions = []
  selected = null
  $('results').hidden = true
}

function allowed(action) {
  return prep.legalActions.some(candidate =>
    Object.entries(action).every(([key, value]) => candidate[key] === value)
  )
}

function change(action) {
  return task(async () => {
    const next = [...actions, action]
    prep = await request('/api/preview', { ...input(), actions: next })
    actions = next
    selected = null
    $('results').hidden = true
  })
}

function grid(id, units, rows, editable) {
  const grid = $(id)
  grid.replaceChildren()
  for (const y of rows) for (let x = 0; x < 8; x += 1) {
    const unit = units.find(p => p.x === x && p.y === y)
    const square = element(editable ? 'button' : 'div', undefined, 'square')
    const move = { type: 'move', unit: selected, x, y }
    const canMove = editable && selected && allowed(move)
    if (editable) {
      square.type = 'button'
      square.disabled = busy || (!unit && !canMove)
      square.setAttribute('aria-label', unit ? names(unit.name) : 'Empty square, column ' + (x + 1) + ', row ' + y)
      square.onclick = () => {
        if (unit?.id === selected) { selected = null; render() }
        else if (canMove) change(move)
        else if (unit) { selected = unit.id; render() }
      }
    }
    if (canMove) square.classList.add('legal')
    if (unit) {
      square.classList.add('filled')
      if (editable && unit.id === selected) square.classList.add('selected')
      const stars = '★'.repeat(unit.stars || 1)
      square.append(element('span', stars, 'stars'), element('span', names(unit.name), 'unit'))
      if (unit.items.length) square.append(element('span', unit.items.length + (unit.items.length === 1 ? ' item' : ' items'), 'item-count'))
      square.title = [names(unit.name), ...unit.items.map(names)].join(' · ')
    }
    grid.append(square)
  }
}

function render() {
  const scenario = setup.scenario
  $('round-meta').textContent = 'Stage ' + scenario.stage + ' · ' + scenario.hp + ' HP · ' + prep.active + '/' + prep.capacity + ' fielded'
  $('enemy-heading').textContent = opponent.value === 'self' ? 'Your original board' : names(setup.opponent.name)
  const isBot = catalog.bots.some(bot => bot.id === opponent.value)
  $('enemy-meta').textContent = isBot ? setup.opponent.elo + ' community bot Elo'
    : opponent.value === 'recorded' ? 'Recorded opponent' : 'Frozen replay board'
  $('original-info').textContent = scenario.original === 'UNKNOWN'
    ? 'Replay baseline uses the original placement and items.'
    : 'Original fight · ' + names(scenario.original) + ' · ' + names(scenario.weather)
  $('economy').textContent = prep.gold + ' gold · Level ' + prep.level + (prep.level < 9 ? ' · ' + prep.xp + '/' + prep.xpNeeded + ' XP' : '')
  $('reroll').textContent = prep.freeRolls ? 'Reroll · free' : 'Reroll · 1g'
  $('reroll').disabled = busy || !allowed({ type: 'reroll' })
  $('xp').disabled = busy || !allowed({ type: 'xp' })
  $('fight').disabled = busy || !allowed({ type: 'fight' })
  $('reset').disabled = busy || !actions.length
  $('sell').hidden = !selected || !allowed({ type: 'sell', unit: selected })
  $('sell').disabled = busy
  grid('player-board', prep.player.units, [3,2,1], true)
  grid('bench', prep.player.units, [0], true)
  grid('enemy-board', setup.opponent.units, [3,2,1], false)
  $('shop').replaceChildren(...prep.shop.map(offer => {
    const button = element('button', undefined, 'offer')
    button.type = 'button'
    button.disabled = busy || !allowed({ type: 'buy', index: offer.index })
    button.append(element('span', offer.cost ? names(offer.name) : '—'))
    if (offer.cost) button.append(element('span', offer.cost + 'g', 'cost'))
    button.onclick = () => change({ type: 'buy', index: offer.index })
    return button
  }))
}

function showResults(trials, gold) {
  const container = $('results')
  const average = key => trials.reduce((sum, trial) => sum + trial[key].hpSwing, 0) / trials.length
  const signed = n => (n > 0 ? '+' : '') + (Number.isInteger(n) ? n : n.toFixed(1))
  const wins = key => trials.filter(t => t[key].outcome === 'win').length
  const result = trials[0].result
  const stats = element('div', undefined, 'result-stats')
  const difference = average('result') - average('baseline')
  for (const [value, label] of [
    [wins('baseline') + '/' + trials.length, 'Original wins'],
    [wins('result') + '/' + trials.length, 'New wins'],
    [signed(difference), 'Change in average HP swing'],
    [gold + 'g', 'Gold left']
  ]) {
    const stat = element('div')
    stat.append(element('strong', value), element('span', label))
    stats.append(stat)
  }
  const detail = element('details')
  detail.append(element('summary', 'First trial · ' + names(result.outcome) + ' · ' + names(result.weather) + ' · ' + result.seconds.toFixed(1) + 's'))
  const table = element('table')
  const head = element('tr')
  for (const col of ['Your Pokémon', 'Damage', 'Time eliminated']) head.append(element('th', col))
  const thead = element('thead')
  thead.append(head)
  table.append(thead)
  const tbody = element('tbody')
  for (const unit of result.blue) {
    const row = element('tr')
    row.append(element('td', names(unit.name)), element('td', unit.damage), element('td', unit.diedAt === null ? 'Survived' : unit.diedAt.toFixed(1) + 's'))
    tbody.append(row)
  }
  table.append(tbody)
  detail.append(table)
  container.replaceChildren(stats, detail)
  container.hidden = false
}

round.onchange = () => task(loadSetup)
opponent.onchange = () => task(loadSetup)
seed.onchange = () => task(resetBoard)
$('new-seed').onclick = () => task(async () => {
  seed.value = String(crypto.getRandomValues(new Uint32Array(1))[0])
  await resetBoard()
})
$('reset').onclick = () => task(resetBoard)
$('sell').onclick = () => change({ type: 'sell', unit: selected })
$('reroll').onclick = () => change({ type: 'reroll' })
$('xp').onclick = () => change({ type: 'xp' })
$('fight').onclick = () => task(async () => {
  const result = await request('/api/compare', { ...input(), trials: Number($('trials').value) })
  showResults(result.trials, result.gold)
}, 'Running matched fights…')
$('file').onchange = event => task(async () => {
  const file = event.target.files[0]
  if (!file) return
  const known = new Set(catalog?.rounds.map(item => item.id))
  const response = await fetch('/api/import?' + new URLSearchParams({ name: file.name }), { method: 'POST', body: file })
  const data = await response.json()
  if (!response.ok) throw new Error(data.error)
  const fresh = await request('/api/catalog')
  await loadCatalog(fresh.rounds.find(item => !known.has(item.id))?.id)
  event.target.value = ''
}, 'Reading replay…')
task(loadCatalog, 'Loading practice rounds…')
