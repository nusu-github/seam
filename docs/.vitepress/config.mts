import fs from 'node:fs'
import path from 'node:path'
import { fileURLToPath } from 'node:url'
import { defineConfig } from 'vitepress'

const __dirname = path.dirname(fileURLToPath(import.meta.url))
const docsDir = path.resolve(__dirname, '..')
const seamGrammarPath = path.resolve(
  docsDir,
  '../editors/vscode/syntaxes/seam.tmLanguage.json'
)
const seamGrammar = JSON.parse(fs.readFileSync(seamGrammarPath, 'utf-8'))

const mcfunctionGrammar = {
  name: 'mcfunction',
  scopeName: 'source.mcfunction',
  patterns: [
    {
      name: 'comment.line.number-sign.mcfunction',
      match: '^\\s*#.*$'
    },
    {
      name: 'variable.other.macro.mcfunction',
      match: '\\$\\([A-Za-z0-9_]+\\)'
    },
    {
      name: 'keyword.control.macro-prefix.mcfunction',
      match: '^\\s*\\$'
    },
    {
      name: 'keyword.control.mcfunction',
      match:
        '\\b(execute|run|if|unless|as|at|positioned|align|anchored|facing|in|on|rotated|store|result|success|summon|return|fail|function|schedule|append|replace|clear)\\b'
    },
    {
      name: 'support.function.command.mcfunction',
      match:
        '\\b(scoreboard|players|objectives|get|set|add|remove|operation|matches|enable|reset|data|modify|merge|storage|entity|block|from|value|compute|default|integer|float|predicate|tag|tellraw|title|bossbar|particle|playsound|effect|give|kill|tp|teleport|time|query|gametime|gamerule|forceload|setblock|damage|random|rotate)\\b'
    },
    {
      name: 'variable.language.selector.mcfunction',
      match: '@[aeprsnb]\\b'
    },
    {
      name: 'string.quoted.double.mcfunction',
      begin: '"',
      end: '"',
      patterns: [
        {
          name: 'constant.character.escape.mcfunction',
          match: '\\\\.'
        }
      ]
    },
    {
      name: 'constant.numeric.coordinate.mcfunction',
      match: '[~^](?:-?[0-9]+(?:\\.[0-9]+)?)?'
    },
    {
      name: 'constant.numeric.mcfunction',
      match:
        '(?<![A-Za-z0-9_])-?[0-9]+(?:\\.[0-9]+)?[bBsSlLfFdDts]?(?![A-Za-z0-9_])'
    }
  ]
}

const isOffline = process.env.VITEPRESS_OFFLINE === '1'
const base = isOffline ? './' : (process.env.VITEPRESS_BASE ?? '/')

export default defineConfig({
  title: 'Seam',
  description:
    'Building a verified systems compiler for Minecraft Java Edition 26.3 — and why development stopped at v0.3.0.',
  lang: 'en-US',
  base,
  mpa: isOffline,
  cleanUrls: false,
  srcExclude: ['decisions.md'],

  markdown: {
    defaultHighlightLang: 'seam',
    languages: [
      {
        ...seamGrammar,
        name: 'seam',
        scopeName: 'source.seam',
        aliases: ['Seam']
      },
      {
        ...mcfunctionGrammar,
        name: 'mcfunction',
        scopeName: 'source.mcfunction',
        aliases: ['mcf']
      }
    ]
  },

  themeConfig: {
    siteTitle: 'Seam',

    nav: [
      { text: 'Post-Mortem', link: '/' },
      {
        text: 'Releases',
        link: 'https://github.com/nusu-github/seam/releases'
      }
    ],

    sidebar: false,

    outline: {
      level: [2, 3],
      label: 'Contents'
    },

    socialLinks: [
      { icon: 'github', link: 'https://github.com/nusu-github/seam' }
    ],

    footer: {
      message:
        'Archived at v0.3.0 · Released under the BSD 2-Clause License.',
      copyright:
        'Compiler target: Minecraft Java Edition 26.3 (data pack format 121.0).'
    }
  }
})
