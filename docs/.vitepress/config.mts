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
    file: 'install.md',
    title: 'Getting Started',
    section: 'Guide',
    summary:
      'Installing the compiler from a release archive or with Cargo, the VS Code extension, building a first pack and loading it into a world.'
  },
  {
    file: 'tutorial.md',
    title: 'Seam in 15 Minutes',
    section: 'Guide',
    summary:
      'Self-contained hands-on tutorial: execution context rows, entity classes and relations, static command-chain budgets, async/await coroutines, debug contracts, events and periodic tasks, pack merging, and multi-file imports.'
  },
  {
    file: 'migration.md',
    title: 'Migrating a Data Pack',
    section: 'Guide',
    summary:
      'Incremental adoption guide: merging an existing data pack with --merge, calling across the boundary via extern fn and physical score/tag bindings, and lifting mcfunction code into Seam one function at a time.'
  },
  {
    file: 'security.md',
    title: 'Security Considerations',
    section: 'Guide',
    summary:
      'What the compiler checks and what it cannot: /trigger values as input, other data packs and pack order, compiler-owned names, extern fn bounds, debug builds, chains cut by the limit, and what the world keeps across builds.'
  },
  {
    file: 'roadmap.md',
    title: 'Roadmap',
    section: 'Guide',
    summary:
      'Planned milestones through v1.0.0, as themes with their issues.'
  },
  {
    file: 'language/lexical.md',
    title: 'Lexical Structure',
    section: 'Language',
    summary:
      'Encoding, comments, identifiers, literals, time literals, coordinates, statement termination, keywords and built-in names.'
  },
  {
    file: 'language/program.md',
    title: 'Programs and Files',
    section: 'Language',
    summary:
      'Root file and namespace, import, top-level items, entities versus values, entry points and the order of a tick, load order, stable public names, the output directory.'
  },
  {
    file: 'language/entities.md',
    title: 'Entities',
    section: 'Language',
    summary:
      'Entity classes, inheritance, score/tag/nbt fields and physical names, multiplicity tiers, relations, captures, summon, attach and detach, records, kill and sweep every.'
  },
  {
    file: 'language/values.md',
    title: 'Values and Locations',
    section: 'Language',
    summary:
      'score, nbt and const locations; int, float, bool, string and enum; globals and constants; compile-time evaluation with const for and const if; entity nbt fields and the per-tick NBT price tags.'
  },
  {
    file: 'language/functions.md',
    title: 'Functions and Context Rows',
    section: 'Language',
    summary:
      'Signatures, parameters and returns, context rows (this, at, in) and their checking, when guards, fork guards, recursion, extern fn.'
  },
  {
    file: 'language/statements.md',
    title: 'Statements and Expressions',
    section: 'Language',
    summary:
      'The statement forms, if/match/loops/context blocks, return/break/continue, operator precedence, and the built-in functions.'
  },
  {
    file: 'language/commands.md',
    title: 'Vanilla Commands',
    section: 'Language',
    summary:
      'Vanilla 26.3 commands as statements: command-tree validation, context inference, ${expr} and dyn splices, text component splices, unchecked commands, and the boundary of guarantees.'
  },
  {
    file: 'language/selectors.md',
    title: 'Selectors',
    section: 'Language',
    summary:
      'Selector arguments in Seam, class names and fields, range keys and their rules, spatial keys, and the multiplicity of each selector form.'
  },
  {
    file: 'language/coroutines.md',
    title: 'Coroutines',
    section: 'Language',
    summary:
      'async fn, await, start and cancel, what lives across an await, one instance per owner, death and unloading, poll every, and /reload.'
  },
  {
    file: 'language/contracts.md',
    title: 'Contracts and Cost',
    section: 'Language',
    summary:
      'requires, ensures, invariant, assume and cost <= N; what --debug builds check; the chain cost rules, symbolic costs, declared bounds, and what a cut chain leaves behind.'
  },
  {
    file: 'language/events.md',
    title: 'Events and Periodic Entries',
    section: 'Language',
    summary:
      'Action handlers over advancements, scanned handlers over criteria and /trigger, on change handlers, and every <time> blocks.'
  },
  {
    file: 'language/cheatsheet.md',
    title: 'Cheatsheet',
    section: 'Language',
    summary:
      'One screen of forms: keywords, top-level items, statements, clauses, selector arguments, built-in names, time literals.'
  },
  {
    file: 'language/grammar.md',
    title: 'Grammar',
    section: 'Language',
    summary: 'The EBNF grammar of Seam.'
  },
  {
    file: 'glossary.md',
    title: 'Glossary',
    section: 'Language',
    summary:
      'One entry per term the documentation uses in a fixed sense (context row, executor, fork, chain, scan, segment, record, sweep, price tag, physical name, ...), each linking the page that holds its rules.'
  },
  {
    file: 'cli.md',
    title: 'Command-Line Reference',
    section: 'Reference',
    summary:
      'seam check, seam build, seam cost and seam example, their flags, the output directory layout, and how to read the per-function and per-tick cost tables.'
  },
  {
    file: 'internals.md',
    title: 'Compiler Internals & Game Model',
    section: 'Compiler & Internals',
    summary:
      'Five-stage compilation pipeline, Java Edition 26.3 game mechanics, runtime naming and ABI, contract wrapper and coroutine state-machine lowering, worked example, and benchmark cost weights.'
  }
]

const LANGUAGE_PAGES = [
  'lexical',
  'program',
  'entities',
  'values',
  'functions',
  'statements',
  'commands',
  'selectors',
  'coroutines',
  'contracts',
  'events',
  'cheatsheet',
  'grammar'
]

const LLM_FULL_FILES = [
  'install.md',
  'tutorial.md',
  'migration.md',
  'security.md',
  'roadmap.md',
  ...LANGUAGE_PAGES.map((p) => `language/${p}.md`),
  'glossary.md',
  'cli.md',
  'internals.md'
]

function buildLlmsTxt(): string {
  const lines: string[] = [
    '# Seam',
    '',
    '> Seam is a statically typed language that compiles to Minecraft Java Edition 26.3 data packs. It captures in its type system the execution context (`this`, `at`, `in`) that `execute` establishes, where each value lives (`score`, `nbt`, `const`), how many entities a selector yields (`T`, `T?`, `Query<T>`), worst-case per-function and per-tick command-chain costs (`cost <= N`, `seam cost --tick`), declarative event and periodic entry points (`on`, `every`), and multi-tick control flow (`async fn` / `await`).',
    '',
    'For a single-file bundle containing the getting-started page, the tutorial, the migration guide, the roadmap, the thirteen pages of the language description, the command-line reference, and the compiler internals, read [llms-full.txt](llms-full.txt).',
    ''
  ]

  const sections = ['Guide', 'Language', 'Reference', 'Compiler & Internals']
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
    '> This file concatenates docs/install.md, docs/tutorial.md, docs/migration.md, docs/security.md, docs/roadmap.md, docs/language/*.md, docs/glossary.md, docs/cli.md, and docs/internals.md.',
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
  srcExclude: ['decisions.md'],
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
          { text: 'Getting Started', link: '/install' },
          { text: '15-Minute Tutorial', link: '/tutorial' },
          { text: 'Migrating a Data Pack', link: '/migration' },
          { text: 'Security Considerations', link: '/security' },
          { text: 'Roadmap', link: '/roadmap' }
        ]
      },
      {
        text: 'Language',
        items: [
          { text: 'Programs and Files', link: '/language/program' },
          { text: 'Entities', link: '/language/entities' },
          { text: 'Functions and Context Rows', link: '/language/functions' },
          { text: 'Vanilla Commands', link: '/language/commands' },
          { text: 'Cheatsheet', link: '/language/cheatsheet' },
          { text: 'Grammar', link: '/language/grammar' },
          { text: 'Glossary', link: '/glossary' }
        ]
      },
      {
        text: 'Reference',
        items: [
          { text: 'Command-Line Reference', link: '/cli' },
          { text: 'Compiler Internals & Game Model', link: '/internals' }
        ]
      },
      {
        text: 'LLMs',
        items: [
          { text: 'llms.txt (Index)', link: `${base}llms.txt`, target: '_blank' },
          { text: 'llms-full.txt (Full Bundle)', link: `${base}llms-full.txt`, target: '_blank' }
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
          { text: 'Overview', link: '/' },
          { text: 'Getting Started', link: '/install' },
          { text: '15-Minute Tutorial', link: '/tutorial' },
          { text: 'Migrating a Data Pack', link: '/migration' },
          { text: 'Security Considerations', link: '/security' },
          { text: 'Roadmap', link: '/roadmap' }
        ]
      },
      {
        text: 'Language',
        items: [
          { text: 'Lexical Structure', link: '/language/lexical' },
          { text: 'Programs and Files', link: '/language/program' },
          { text: 'Entities', link: '/language/entities' },
          { text: 'Values and Locations', link: '/language/values' },
          { text: 'Functions and Context Rows', link: '/language/functions' },
          { text: 'Statements and Expressions', link: '/language/statements' },
          { text: 'Vanilla Commands', link: '/language/commands' },
          { text: 'Selectors', link: '/language/selectors' },
          { text: 'Coroutines', link: '/language/coroutines' },
          { text: 'Contracts and Cost', link: '/language/contracts' },
          { text: 'Events and Periodic Entries', link: '/language/events' },
          { text: 'Cheatsheet', link: '/language/cheatsheet' },
          { text: 'Grammar', link: '/language/grammar' },
          { text: 'Glossary', link: '/glossary' }
        ]
      },
      {
        text: 'Reference',
        items: [{ text: 'Command-Line Reference', link: '/cli' }]
      },
      {
        text: 'Compiler & Internals',
        items: [
          { text: 'Internals & Game Model', link: '/internals' }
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
      fs.mkdirSync(path.dirname(dest), { recursive: true })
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
