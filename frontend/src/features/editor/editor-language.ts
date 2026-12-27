import { StreamLanguage, type StreamParser } from '@codemirror/language';
import type { Extension } from '@codemirror/state';

export type EditableLanguage =
  | 'text'
  | 'markdown'
  | 'xml'
  | 'html'
  | 'json'
  | 'toml'
  | 'yaml'
  | 'properties'
  | 'shell'
  | 'javascript'
  | 'typescript'
  | 'python'
  | 'rust'
  | 'css'
  | 'go'
  | 'ruby'
  | 'sql'
  | 'c'
  | 'cpp'
  | 'java'
  | 'csharp'
  | 'kotlin'
  | 'scala'
  | 'dart'
  | 'objectivec'
  | 'objectivecpp'
  | 'swift'
  | 'php'
  | 'lua'
  | 'perl'
  | 'powershell'
  | 'r'
  | 'haskell'
  | 'groovy'
  | 'julia'
  | 'erlang'
  | 'cmake'
  | 'protobuf'
  | 'diff'
  | 'vb'
  | 'pascal'
  | 'dockerfile'
  | 'nginx';

export function editableLanguageForExtension(
  extension: string | undefined,
  fileName = '',
): EditableLanguage {
  const lowerName = fileName.toLowerCase();
  if (lowerName === '.env' || lowerName.startsWith('.env.') || lowerName === '.editorconfig')
    return 'properties';
  if (lowerName === 'dockerfile') return 'dockerfile';
  if (lowerName === 'cmakelists.txt') return 'cmake';
  if (lowerName === 'nginx.conf') return 'nginx';
  switch (extension?.toLowerCase()) {
    case 'txt':
      return 'text';
    case 'md':
    case 'markdown':
      return 'markdown';
    case 'xml':
    case 'svg':
      return 'xml';
    case 'html':
    case 'htm':
      return 'html';
    case 'json':
    case 'geojson':
    case 'jsonc':
      return 'json';
    case 'toml':
      return 'toml';
    case 'yaml':
    case 'yml':
      return 'yaml';
    case 'ini':
    case 'cfg':
    case 'conf':
    case 'properties':
      return 'properties';
    case 'sh':
    case 'bash':
    case 'zsh':
      return 'shell';
    case 'js':
    case 'mjs':
    case 'cjs':
    case 'jsx':
      return 'javascript';
    case 'ts':
    case 'mts':
    case 'cts':
    case 'tsx':
      return 'typescript';
    case 'py':
    case 'pyw':
      return 'python';
    case 'rs':
      return 'rust';
    case 'css':
    case 'scss':
    case 'less':
      return 'css';
    case 'go':
      return 'go';
    case 'rb':
      return 'ruby';
    case 'sql':
      return 'sql';
    case 'c':
    case 'h':
      return 'c';
    case 'cpp':
    case 'cc':
    case 'cxx':
    case 'hpp':
    case 'hh':
    case 'hxx':
      return 'cpp';
    case 'java':
      return 'java';
    case 'cs':
      return 'csharp';
    case 'kt':
    case 'kts':
      return 'kotlin';
    case 'scala':
    case 'sc':
      return 'scala';
    case 'dart':
      return 'dart';
    case 'm':
      return 'objectivec';
    case 'mm':
      return 'objectivecpp';
    case 'swift':
      return 'swift';
    case 'php':
    case 'phtml':
      return 'php';
    case 'lua':
      return 'lua';
    case 'pl':
    case 'pm':
      return 'perl';
    case 'ps1':
    case 'psm1':
      return 'powershell';
    case 'r':
      return 'r';
    case 'hs':
      return 'haskell';
    case 'groovy':
    case 'gradle':
      return 'groovy';
    case 'jl':
      return 'julia';
    case 'erl':
    case 'hrl':
      return 'erlang';
    case 'cmake':
      return 'cmake';
    case 'proto':
      return 'protobuf';
    case 'diff':
    case 'patch':
      return 'diff';
    case 'vb':
    case 'vbs':
      return 'vb';
    case 'pas':
    case 'pp':
      return 'pascal';
    default:
      return 'text';
  }
}

type Loader = () => Promise<Extension>;

/** A legacy stream mode, for the languages without a Lezer parser. */
function stream<State>(load: () => Promise<StreamParser<State>>): Loader {
  return async () => StreamLanguage.define(await load());
}

// Every parser is a dynamic import, so a language costs nothing until a file of it is shown.
const clike = () => import('@codemirror/legacy-modes/mode/clike');
const lezerCpp: Loader = async () => (await import('@codemirror/lang-cpp')).cpp();
const javascript =
  (typescript: boolean): Loader =>
  async () =>
    (await import('@codemirror/lang-javascript')).javascript({ jsx: true, typescript });

const LOADERS: Record<Exclude<EditableLanguage, 'text'>, Loader> = {
  markdown: async () => (await import('@codemirror/lang-markdown')).markdown(),
  xml: async () => (await import('@codemirror/lang-xml')).xml(),
  html: async () => (await import('@codemirror/lang-html')).html(),
  json: async () => (await import('@codemirror/lang-json')).json(),
  javascript: javascript(false),
  typescript: javascript(true),
  python: async () => (await import('@codemirror/lang-python')).python(),
  rust: async () => (await import('@codemirror/lang-rust')).rust(),
  c: lezerCpp,
  cpp: lezerCpp,
  java: async () => (await import('@codemirror/lang-java')).java(),
  go: async () => (await import('@codemirror/lang-go')).go(),
  css: async () => (await import('@codemirror/lang-css')).css(),
  sql: async () => (await import('@codemirror/lang-sql')).sql(),
  yaml: async () => (await import('@codemirror/lang-yaml')).yaml(),
  php: async () => (await import('@codemirror/lang-php')).php(),
  toml: stream(async () => (await import('@codemirror/legacy-modes/mode/toml')).toml),
  properties: stream(
    async () => (await import('@codemirror/legacy-modes/mode/properties')).properties,
  ),
  shell: stream(async () => (await import('@codemirror/legacy-modes/mode/shell')).shell),
  ruby: stream(async () => (await import('@codemirror/legacy-modes/mode/ruby')).ruby),
  csharp: stream(async () => (await clike()).csharp),
  kotlin: stream(async () => (await clike()).kotlin),
  scala: stream(async () => (await clike()).scala),
  dart: stream(async () => (await clike()).dart),
  objectivec: stream(async () => (await clike()).objectiveC),
  objectivecpp: stream(async () => (await clike()).objectiveCpp),
  swift: stream(async () => (await import('@codemirror/legacy-modes/mode/swift')).swift),
  lua: stream(async () => (await import('@codemirror/legacy-modes/mode/lua')).lua),
  perl: stream(async () => (await import('@codemirror/legacy-modes/mode/perl')).perl),
  powershell: stream(
    async () => (await import('@codemirror/legacy-modes/mode/powershell')).powerShell,
  ),
  r: stream(async () => (await import('@codemirror/legacy-modes/mode/r')).r),
  haskell: stream(async () => (await import('@codemirror/legacy-modes/mode/haskell')).haskell),
  groovy: stream(async () => (await import('@codemirror/legacy-modes/mode/groovy')).groovy),
  julia: stream(async () => (await import('@codemirror/legacy-modes/mode/julia')).julia),
  erlang: stream(async () => (await import('@codemirror/legacy-modes/mode/erlang')).erlang),
  cmake: stream(async () => (await import('@codemirror/legacy-modes/mode/cmake')).cmake),
  protobuf: stream(async () => (await import('@codemirror/legacy-modes/mode/protobuf')).protobuf),
  diff: stream(async () => (await import('@codemirror/legacy-modes/mode/diff')).diff),
  vb: stream(async () => (await import('@codemirror/legacy-modes/mode/vb')).vb),
  pascal: stream(async () => (await import('@codemirror/legacy-modes/mode/pascal')).pascal),
  dockerfile: stream(
    async () => (await import('@codemirror/legacy-modes/mode/dockerfile')).dockerFile,
  ),
  nginx: stream(async () => (await import('@codemirror/legacy-modes/mode/nginx')).nginx),
};

// One instance per language: reconfiguring an editor with a new one would reparse the document
// and unfold everything.
const loaded = new Map<EditableLanguage, Extension>([['text', []]]);
const pending = new Map<EditableLanguage, Promise<Extension>>();

/** The language's extension when it has been loaded, without loading it. */
export function loadedLanguage(language: EditableLanguage): Extension | undefined {
  return loaded.get(language);
}

/** Loads the language's parser on first use. A failed load can be tried again. */
export function loadLanguage(language: EditableLanguage): Promise<Extension> {
  const ready = loaded.get(language);
  if (ready !== undefined || language === 'text') return Promise.resolve(ready ?? []);
  let promise = pending.get(language);
  if (promise === undefined) {
    promise = LOADERS[language]()
      .then((extension) => {
        loaded.set(language, extension);
        return extension;
      })
      .finally(() => pending.delete(language));
    pending.set(language, promise);
  }
  return promise;
}

let jsonLint: Extension | undefined;
let jsonLintPending: Promise<Extension> | undefined;

/** The linter's extension when it has been loaded; languages without one have an empty one. */
export function loadedLinter(language: EditableLanguage): Extension | undefined {
  return language === 'json' ? jsonLint : [];
}

/** The problem markers shown while editing; only JSON has a linter. */
export function loadLinter(language: EditableLanguage): Promise<Extension> {
  const ready = loadedLinter(language);
  if (ready !== undefined) return Promise.resolve(ready);
  jsonLintPending ??= Promise.all([import('@codemirror/lint'), import('@codemirror/lang-json')])
    .then(([lint, json]) => {
      jsonLint = lint.linter(json.jsonParseLinter());
      return jsonLint;
    })
    .finally(() => {
      jsonLintPending = undefined;
    });
  return jsonLintPending;
}
