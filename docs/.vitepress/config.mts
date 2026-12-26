import { defineConfig } from 'vitepress'
import { extendMarkdown } from './markdown'

const repository = 'https://github.com/payroof/stor'
const site = 'https://payroof.github.io/stor/'

export default defineConfig({
  title: 'Stor',
  description: 'Run an online store from a Google Sheet and get paid in crypto.',
  lang: 'en',
  base: '/stor/',
  cleanUrls: true,
  lastUpdated: true,
  sitemap: { hostname: site },
  head: [
    ['link', { rel: 'icon', href: '/stor/favicon.svg' }],
    ['meta', { property: 'og:type', content: 'website' }],
    ['meta', { property: 'og:site_name', content: 'Stor' }],
  ],
  transformPageData(page) {
    const path = page.relativePath.replace(/(^|\/)index\.md$/, '$1').replace(/\.md$/, '')
    page.frontmatter.head ??= []
    page.frontmatter.head.push(
      ['link', { rel: 'canonical', href: site + path }],
      ['meta', { property: 'og:title', content: page.title }],
      ['meta', { property: 'og:description', content: page.description }],
    )
  },
  markdown: { config: extendMarkdown(repository) },
  themeConfig: {
    logo: { light: '/logo-light.svg', dark: '/logo-dark.svg', alt: '' },
    outline: [2, 3],
    search: { provider: 'local' },
    nav: [
      { text: 'Guide', link: '/getting-started', activeMatch: '/(getting-started|google-sheets)' },
      { text: 'Sell access', link: '/access' },
      { text: 'HTTP API', link: '/http-api' },
      {
        text: 'Projects',
        items: [
          { text: 'Payroof', link: 'https://payroof.github.io/payroof/' },
          { text: 'Wallet', link: 'https://payroof.github.io/wallet/' },
          { text: 'Roofer', link: 'https://payroof.github.io/roofer/' },
        ],
      },
    ],
    sidebar: [
      {
        text: 'Open a store',
        items: [
          { text: 'Getting started', link: '/getting-started' },
          { text: 'The sheet', link: '/google-sheets' },
        ],
      },
      {
        text: 'Connect your systems',
        items: [
          { text: 'Access', link: '/access' },
          { text: 'Events', link: '/events' },
          { text: 'HTTP API', link: '/http-api' },
        ],
      },
      {
        text: 'Run a server',
        items: [
          { text: 'Configuration', link: '/configuration' },
          { text: 'How Stor works', link: '/architecture' },
        ],
      },
      {
        text: 'Contribute',
        items: [
          { text: 'Development', link: '/development' },
          { text: 'Changelog', link: '/changelog' },
        ],
      },
    ],
    socialLinks: [{ icon: 'github', link: repository }],
    editLink: { pattern: `${repository}/edit/main/docs/:path`, text: 'Edit this page' },
  },
})
