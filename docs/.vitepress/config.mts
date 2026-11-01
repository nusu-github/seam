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
        '\\b(scoreboard|players|objectives|get|set|add|remove|operation|matches|enable|reset|data|modify|merge|storage|entity|block|from|value|compute|default|integer|float|predicate|tag|tellraw|title|bossbar|particle|playsound|effect|give|kill|tp|teleport|time|query|gametime|gamerule|forceload)\\b'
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
      match: '(?<![A-Za-z0-9_])-?[0-9]+(?:\\.[0-9]+)?[bBsSlLfFdDts]?(?![A-Za-z0-9_])'
    }
  ]
}

const ebnfGrammar = {
  name: 'ebnf',
  scopeName: 'source.ebnf',
  patterns: [
    {
      name: 'comment.block.ebnf',
      begin: '\\(\\*',
      end: '\\*\\)'
    },
    {
      name: 'string.quoted.double.ebnf',
      begin: '"',
      end: '"'
    },
    {
      name: 'constant.other.token.ebnf',
      match: '\\b[A-Z][A-Z0-9_]*\\b'
    },
    {
      name: 'keyword.operator.ebnf',
      match: '[=|;]'
    },
    {
      name: 'entity.name.Rule.ebnf',
      match: '^\\s*[a-z_][a-z0-9_]*(?=\\s*=)'
    }
  ]
}

const isOffline = process.env.VITEPRESS_OFFLINE === '1'
const base = isOffline ? './' : (process.env.VITEPRESS_BASE ?? '/')

const DOC_PAGES = [
  {
    file: 'tutorial.md',
    title: 'Seam in Fifteen Minutes',
    section: 'Guide',
    summary:
      'Hands-on walkthrough of Seam through the example programs: context rows, entity classes, static cost budgets, async/await coroutines, debug contracts, and pack merging.'
  },
  {
    file: 'migration.md',
    title: 'Migrating a Data Pack',
    section: 'Guide',
    summary:
      'Incremental adoption guide: merging an existing data pack with --merge, calling across the boundary via stable function names, and lifting mcfunction code into Seam one function at a time.'
  },
  {
    file: 'syntax.md',
    title: 'Surface Syntax',
    section: 'Language Reference',
    summary:
      'Lexical structure, declarations, statements, vanilla commands and splices, expressions, selectors, types, EBNF grammar, and the complete Boss example.'
  },
  {
    file: 'spec.md',
    title: 'Language Specification',
    section: 'Language Reference',
    summary:
      'Normative semantics of Seam: context requirement rows, entity multiplicity tiers, value locations (score, nbt, const), functions and recursion, dyn macros, contracts, flat async coroutines, and symbolic chain cost rules.'
  },
  {
    file: 'internals.md',
    title: 'Compiler Internals and Game Model',
    section: 'Compiler & Internals',
    summary:
      'Five-stage compilation pipeline, Java Edition 26.3 game mechanics and server measurements, runtime naming and ABI, contract wrapper and coroutine state-machine lowering, worked example, and benchmark cost weights.'
  },
  {
    file: 'decisions.md',
    title: 'Decision Log (ADR)',
    section: 'Compiler & Internals',
    summary:
      'Architectural decision records (D1–D34) documenting the context, decisions, consequences, and rejected alternatives across the language and compiler.'
  }
]

const LLM_FULL_FILES = [
  'tutorial.md',
  'migration.md',
  'syntax.md',
  'spec.md',
  'internals.md'
]

function buildLlmsTxt(): string {
  const lines: string[] = [
    '# Seam',
    '',
    '> Seam is a language that compiles to Minecraft Java Edition 26.3 data packs. It captures in its type system the execution context (`this`, `at`, `in`) that `execute` establishes, where each value lives (`score`, `nbt`, `const`), how many entities a selector yields (`T`, `T?`, `Query<T>`), worst-case command-chain costs (`cost <= N`), and multi-tick control flow (`async fn` / `await`).',
    '',
    'For a single-file bundle containing the complete tutorial, migration guide, syntax reference, language specification, and compiler internals, read [llms-full.txt](llms-full.txt).',
    ''
  ]

  const sections = ['Guide', 'Language Reference', 'Compiler & Internals']
  for (const section of sections) {
    lines.push(`## ${section}`, '')
    for (const page of DOC_PAGES.filter((p) => p.section === section)) {
      lines.push(`- [${page.title}](${page.file}): ${page.summary}`)
    }
    lines.push('')
  }

  lines.push(
    '## Full Bundle',
    '',
    '- [Complete Documentation Bundle (llms-full.txt)](llms-full.txt): Single concatenated Markdown file of the Guide, Language Reference, and Compiler Internals for LLM context windows.',
    ''
  )

  return lines.join('\n')
}

function buildLlmsFullTxt(): string {
  const parts: string[] = [
    '# Seam — Complete Documentation for LLMs',
    '',
    '> Target: Minecraft Java Edition 26.3 (data pack format 121.0).',
    '> Repository: https://github.com/nusu-github/seam',
    '> This file concatenates docs/tutorial.md, docs/migration.md, docs/syntax.md, docs/spec.md, and docs/internals.md.',
    ''
  ]

  for (const filename of LLM_FULL_FILES) {
    const filePath = path.join(docsDir, filename)
    const content = fs.readFileSync(filePath, 'utf-8').replace(/\r\n/g, '\n').trim()
    parts.push(
      '================================================================================',
      `FILE: docs/${filename}`,
      '================================================================================',
      '',
      content,
      ''
    )
  }

  return parts.join('\n')
}

export default defineConfig({
  title: 'Seam',
  description:
    'A typed language that compiles to Minecraft Java Edition 26.3 data packs',
  lang: 'en-US',
  base,
  mpa: isOffline,
  cleanUrls: false,
  ignoreDeadLinks: [
    // Generated during buildEnd into outDir:
    /\/llms(-full)?\.txt$/
  ],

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
      },
      {
        ...ebnfGrammar,
        name: 'ebnf',
        scopeName: 'source.ebnf'
      }
    ]
  },

  themeConfig: {
    nav: [
      {
        text: 'Guide',
        items: [
          { text: 'Overview', link: '/' },
          { text: 'Seam in 15 Minutes', link: '/tutorial' },
          { text: 'Migrating a Data Pack', link: '/migration' }
        ]
      },
      {
        text: 'Reference',
        items: [
          { text: 'Surface Syntax', link: '/syntax' },
          { text: 'Language Specification', link: '/spec' }
        ]
      },
      {
        text: 'Internals',
        items: [
          { text: 'Compiler Internals & Game Model', link: '/internals' },
          { text: 'Decision Log (ADR)', link: '/decisions' }
        ]
      },
      {
        text: 'LLMs',
        items: [
          { text: 'llms.txt (Index)', link: '/llms.txt', target: '_blank' },
          { text: 'llms-full.txt (Full Bundle)', link: '/llms-full.txt', target: '_blank' }
        ]
      },
      {
        text: 'Releases',
        link: 'https://github.com/nusu-github/seam/releases'
      }
    ],

    sidebar: [
      {
        text: 'Guide',
        items: [
          { text: 'Overview & Quick Start', link: '/' },
          { text: 'Seam in 15 Minutes', link: '/tutorial' },
          { text: 'Migrating a Data Pack', link: '/migration' }
        ]
      },
      {
        text: 'Language Reference',
        items: [
          { text: 'Surface Syntax', link: '/syntax' },
          { text: 'Language Specification', link: '/spec' }
        ]
      },
      {
        text: 'Compiler & Internals',
        items: [
          { text: 'Internals & Game Model', link: '/internals' },
          { text: 'Decision Log (ADR)', link: '/decisions' }
        ]
      }
    ],

    outline: {
      level: [2, 3],
      label: 'On this page'
    },

    ...(isOffline
      ? {}
      : {
          search: {
            provider: 'local'
          }
        }),

    socialLinks: [
      { icon: 'github', link: 'https://github.com/nusu-github/seam' }
    ],

    footer: {
      message: 'Released under the BSD 2-Clause License.',
      copyright: 'Targets Minecraft Java Edition 26.3 (pack format 121.0).'
    }
  },

  async buildEnd(siteConfig) {
    const outDir = siteConfig.outDir
    for (const page of DOC_PAGES) {
      const src = path.join(docsDir, page.file)
      const dest = path.join(outDir, page.file)
      fs.copyFileSync(src, dest)
    }
    fs.writeFileSync(path.join(outDir, 'llms.txt'), buildLlmsTxt(), 'utf-8')
    fs.writeFileSync(
      path.join(outDir, 'llms-full.txt'),
      buildLlmsFullTxt(),
      'utf-8'
    )
  }
})
