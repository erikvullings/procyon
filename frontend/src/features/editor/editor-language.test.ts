import { StreamLanguage } from '@codemirror/language';
import { describe, expect, it } from 'vitest';
import { editableLanguageForExtension, loadedLanguage, loadLanguage } from './editor-language';

describe('editableLanguageForExtension', () => {
  it.each([
    ['txt', 'text'],
    ['md', 'markdown'],
    ['markdown', 'markdown'],
    ['xml', 'xml'],
    ['html', 'html'],
    ['svg', 'xml'],
    ['json', 'json'],
    ['geojson', 'json'],
    ['toml', 'toml'],
    ['yaml', 'yaml'],
    ['yml', 'yaml'],
    ['ini', 'properties'],
    ['properties', 'properties'],
    ['sh', 'shell'],
    ['ts', 'typescript'],
    ['tsx', 'typescript'],
    ['mts', 'typescript'],
    ['js', 'javascript'],
    ['jsx', 'javascript'],
    ['mjs', 'javascript'],
    ['py', 'python'],
    ['rs', 'rust'],
    ['css', 'css'],
    ['scss', 'css'],
    ['go', 'go'],
    ['rb', 'ruby'],
    ['sql', 'sql'],
    ['java', 'java'],
    ['c', 'c'],
    ['h', 'c'],
    ['cpp', 'cpp'],
    ['hpp', 'cpp'],
    ['cs', 'csharp'],
    ['kt', 'kotlin'],
    ['scala', 'scala'],
    ['dart', 'dart'],
    ['m', 'objectivec'],
    ['mm', 'objectivecpp'],
    ['swift', 'swift'],
    ['php', 'php'],
    ['lua', 'lua'],
    ['pl', 'perl'],
    ['ps1', 'powershell'],
    ['r', 'r'],
    ['hs', 'haskell'],
    ['groovy', 'groovy'],
    ['gradle', 'groovy'],
    ['jl', 'julia'],
    ['erl', 'erlang'],
    ['cmake', 'cmake'],
    ['proto', 'protobuf'],
    ['diff', 'diff'],
    ['patch', 'diff'],
    ['vb', 'vb'],
    ['pas', 'pascal'],
  ])('maps %s', (extension, expected) =>
    expect(editableLanguageForExtension(extension)).toBe(expected),
  );
  it.each([
    [undefined, '.env', 'properties'],
    [undefined, '.env.local', 'properties'],
    [undefined, '.editorconfig', 'properties'],
    [undefined, '.gitignore', 'text'],
    [undefined, 'Dockerfile', 'dockerfile'],
    [undefined, 'CMakeLists.txt', 'cmake'],
    [undefined, 'nginx.conf', 'nginx'],
  ])('detects filename %s/%s', (extension, fileName, expected) =>
    expect(editableLanguageForExtension(extension, fileName)).toBe(expected),
  );

  it('treats an unknown extension as plain text so content validation decides editability', () =>
    expect(editableLanguageForExtension('unknown')).toBe('text'));
});

describe('loadLanguage', () => {
  it.each([
    'text',
    'markdown',
    'xml',
    'html',
    'json',
    'toml',
    'yaml',
    'properties',
    'shell',
    'javascript',
    'typescript',
    'python',
    'rust',
    'css',
    'go',
    'ruby',
    'sql',
    'c',
    'cpp',
    'java',
    'csharp',
    'kotlin',
    'scala',
    'dart',
    'objectivec',
    'objectivecpp',
    'swift',
    'php',
    'lua',
    'perl',
    'powershell',
    'r',
    'haskell',
    'groovy',
    'julia',
    'erlang',
    'cmake',
    'protobuf',
    'diff',
    'vb',
    'pascal',
    'dockerfile',
    'nginx',
  ] as const)('loads a CodeMirror extension for %s', async (language) => {
    const extension = await loadLanguage(language);
    expect(extension).toBeDefined();
    expect(loadedLanguage(language)).toBe(extension);
  });

  it.each(['python', 'rust', 'c', 'cpp', 'java', 'go', 'css', 'html', 'sql', 'yaml'] as const)(
    'parses %s with a syntax tree rather than a stream mode',
    async (language) => {
      expect(await loadLanguage(language)).not.toBeInstanceOf(StreamLanguage);
    },
  );
});
