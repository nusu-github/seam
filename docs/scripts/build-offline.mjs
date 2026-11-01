import { execSync } from 'node:child_process'
import fs from 'node:fs'
import path from 'node:path'
import { fileURLToPath } from 'node:url'

const __dirname = path.dirname(fileURLToPath(import.meta.url))
const docsDir = path.resolve(__dirname, '..')
const distDir = path.join(docsDir, '.vitepress', 'dist')

execSync('npx vitepress build', {
  cwd: docsDir,
  stdio: 'inherit',
  env: {
    ...process.env,
    VITEPRESS_OFFLINE: '1'
  }
})

// Ensure all root-relative links in top-level HTML files work when opened directly via file://
for (const entry of fs.readdirSync(distDir)) {
  if (!entry.endsWith('.html')) continue
  const htmlPath = path.join(distDir, entry)
  let html = fs.readFileSync(htmlPath, 'utf-8')
  html = html
    .replace(/href="\/(?![/])/g, 'href="./')
    .replace(/src="\/(?![/])/g, 'src="./')
    .replace(/href="\.\/"/g, 'href="./index.html"')
  fs.writeFileSync(htmlPath, html, 'utf-8')
}

console.log('Offline HTML + LLM Markdown bundle built in docs/.vitepress/dist')
