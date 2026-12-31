<script setup lang="ts">
import { computed, reactive, ref, watch } from 'vue'
import { withBase } from 'vitepress'

type Row = { title: string; price: string; stock: string }
type Product = { title: string; price: string; left: number }

const COLUMNS = ['title', 'price', 'stock'] as const
const LABELS = { title: 'Title', price: 'Price', stock: 'Stock' }
const rows = reactive<Row[]>([
  { title: 'Field guide (PDF)', price: '12 USD', stock: '100' },
  { title: 'Studio license', price: '49 USDC', stock: '25' },
  { title: 'Homepage ad, one month', price: '300 USD', stock: '1' },
])

/** Stor's own checks of a price and a stock, with its messages. */
function read(row: Row, i: number): Product | string {
  const at = `Error: Products row ${i + 2}: `
  const title = row.title.trim()
  const price = row.price.trim().match(/^(\d+(?:\.\d+)?) ([A-Z]{2,10})$/)
  if (!price) return `${at}write a price as amount and unit, like 25 USD`
  if (!/^\d+$/.test(row.stock.trim())) return `${at}Stock must be a whole number`
  return {
    title,
    price: price[2] === 'USD' ? `$${price[1]}` : `${price[1]} ${price[2]}`,
    left: Number(row.stock),
  }
}

const live = ref<Product[]>([])
const error = ref('')
watch(
  rows,
  () => {
    const read_ = rows.map(read)
    const wrong = read_.find((r) => typeof r === 'string')
    error.value = typeof wrong === 'string' ? wrong : ''
    // A sheet with a mistake keeps the last good catalog online.
    if (!wrong) live.value = read_ as Product[]
  },
  { immediate: true },
)
const status = computed(() => error.value || `Live · ${live.value.length} products`)

const paths = [
  ['/getting-started', 'Open a store', 'From an empty sheet to a first sale'],
  ['/google-sheets', 'Fill in the sheet', 'Every tab and column, with prices, questions, codes and media'],
  ['/access', 'Sell licenses and subscriptions', 'Let your app or site ask who has paid'],
  ['/events', 'Tell your own systems', 'A signed request when an order is paid or needs you'],
  ['/configuration', 'Run your own server', 'One small binary and SQLite'],
]
</script>

<template>
  <div class="home">
    <header class="home-hero">
      <h1>Your store is a spreadsheet.</h1>
      <p>
        Products, prices and stock live in a Google Sheet. Stor turns it into a storefront, takes
        crypto at your own address and delivers the moment the payment confirms.
      </p>
      <div class="home-actions">
        <a class="home-button primary" :href="withBase('/getting-started')">Open a store</a>
        <a class="home-button" :href="withBase('/configuration')">Run a server</a>
      </div>
    </header>

    <section class="home-demo" aria-labelledby="demo">
      <h2 id="demo">Change a cell</h2>
      <p>
        Edit the sheet and the shop follows. Make a mistake, like a stock of “many”: the status names
        the row, and the last good version stays online.
      </p>
      <div class="home-panel">
        <div class="sheet">
          <table>
            <thead>
              <tr>
                <th aria-hidden="true" />
                <th v-for="c in COLUMNS" :key="c" scope="col">{{ LABELS[c] }}</th>
              </tr>
            </thead>
            <tbody>
              <tr v-for="(row, i) in rows" :key="i">
                <th scope="row">{{ i + 2 }}</th>
                <td v-for="c in COLUMNS" :key="c" :class="c">
                  <input v-model="row[c]" :aria-label="`${LABELS[c]}, row ${i + 2}`" spellcheck="false" maxlength="40">
                </td>
              </tr>
            </tbody>
          </table>
          <p class="status" :class="{ error }" role="status"><span>STATUS</span>{{ status }}</p>
        </div>
        <div class="shop">
          <span class="address">your-name.example.com</span>
          <ul>
            <li v-for="(p, i) in live" :key="i" :class="{ sold: !p.left }">
              <strong>{{ p.title }}</strong>
              <span class="price">{{ p.price }}</span>
              <small>{{ p.left ? `${p.left} left` : 'Sold out' }}</small>
            </li>
          </ul>
        </div>
      </div>
    </section>

    <nav class="home-paths" aria-label="Documentation">
      <h2>Where to next</h2>
      <ul>
        <li v-for="[link, title, text] in paths" :key="link">
          <a :href="withBase(link)"><strong>{{ title }}</strong><span>{{ text }}</span></a>
        </li>
      </ul>
    </nav>
  </div>
</template>

<style scoped>
.sheet { background: var(--vp-c-bg); }
table { width: 100%; border-collapse: collapse; table-layout: fixed; font-size: 15px; }
th, td { border-right: 1px solid var(--vp-c-divider); border-bottom: 1px solid var(--vp-c-divider); }
tr > :last-child { border-right: 0; }
th { height: 34px; font-size: 13px; font-weight: 500; color: var(--vp-c-text-2); background: var(--vp-c-bg-soft); }
tr > th:first-child { width: 44px; }
thead th:nth-child(3) { width: 24%; }
thead th:nth-child(4) { width: 18%; }
td input { width: 100%; height: 42px; padding: 0 12px; font: inherit; color: inherit; }
.home td input:focus-visible { outline: 2px solid var(--vp-c-brand-2); outline-offset: -1px; }
.stock input { text-align: right; font-variant-numeric: tabular-nums; }
.status { display: flex; gap: 14px; padding: 11px 16px; font-size: 14px; color: var(--vp-c-brand-1); }
.status span { font-weight: 600; color: var(--vp-c-text-2); }
.status.error { color: var(--vp-c-danger-1); }
.shop { padding: 22px 24px 26px; border-top: 1px solid var(--vp-c-divider); }
.address { font: 13px var(--vp-font-family-mono); color: var(--vp-c-text-2); }
.shop ul { display: grid; grid-template-columns: repeat(3, 1fr); gap: 14px; margin-top: 14px; }
.shop li {
  display: grid;
  grid-template-columns: 1fr auto;
  gap: 18px 12px;
  align-items: end;
  padding: 16px;
  border-radius: 12px;
  background: var(--vp-c-bg);
  box-shadow: 0 1px 2px rgba(0, 0, 0, 0.07);
}
.shop strong { grid-column: 1 / -1; min-height: 48px; font-weight: 600; overflow-wrap: anywhere; }
.shop .price { font-size: 20px; font-weight: 650; font-variant-numeric: tabular-nums; }
.shop small { font-size: 13px; line-height: 24px; color: var(--vp-c-text-2); }
.sold { opacity: 0.55; }
@media (max-width: 767px) {
  .shop ul { grid-template-columns: 1fr; }
  .shop strong { min-height: 0; }
  tr > th:first-child { width: 30px; }
  td input { padding: 0 8px; font-size: 16px; }
  thead th:nth-child(3) { width: 29%; }
  thead th:nth-child(4) { width: 20%; }
}
</style>
