/**
 * Small JSON reader for the mock SKOS importer. `JSON.parse` intentionally discards information
 * that the Rust backend observes: duplicate object keys, the spelling of a number, and lone
 * UTF-16 surrogates. This reader keeps that information in weak metadata alongside ordinary JS
 * values so the rest of the mock can retain its existing validation and state model.
 */

interface MockJsonMetadata {
  readonly duplicates: Set<string>;
  readonly numbers: Map<string, string>;
}

interface ParsedValue {
  readonly value: unknown;
  readonly number?: string;
}

const metadata = new WeakMap<object, MockJsonMetadata>();
const noDuplicates: ReadonlySet<string> = new Set();

export function mockJsonDuplicateKeys(value: unknown): ReadonlySet<string> {
  if (typeof value !== 'object' || value === null) return noDuplicates;
  return metadata.get(value)?.duplicates ?? noDuplicates;
}

export function mockJsonRawNumber(container: unknown, key: string): string | undefined {
  if (typeof container !== 'object' || container === null) return undefined;
  return metadata.get(container)?.numbers.get(key);
}

function isHighSurrogate(code: number): boolean {
  return code >= 0xd800 && code <= 0xdbff;
}

function isLowSurrogate(code: number): boolean {
  return code >= 0xdc00 && code <= 0xdfff;
}

class MockJsonParser {
  private index = 0;

  constructor(private readonly source: string) {}

  parse(): unknown {
    const parsed = this.parseValue();
    this.skipWhitespace();
    if (this.index !== this.source.length) throw this.error();
    return parsed.value;
  }

  private error(): Error {
    return new Error(`Invalid JSON at offset ${this.index}`);
  }

  private skipWhitespace(): void {
    while (
      this.index < this.source.length &&
      [' ', '\t', '\n', '\r'].includes(this.source[this.index] ?? '')
    ) {
      this.index += 1;
    }
  }

  private consume(expected: string): boolean {
    if (this.source[this.index] !== expected) return false;
    this.index += 1;
    return true;
  }

  private expect(expected: string): void {
    if (!this.consume(expected)) throw this.error();
  }

  private parseValue(): ParsedValue {
    this.skipWhitespace();
    const character = this.source[this.index];
    if (character === '{') return this.parseObject();
    if (character === '[') return this.parseArray();
    if (character === '"') return { value: this.parseString() };
    if (this.source.startsWith('true', this.index)) {
      this.index += 4;
      return { value: true };
    }
    if (this.source.startsWith('false', this.index)) {
      this.index += 5;
      return { value: false };
    }
    if (this.source.startsWith('null', this.index)) {
      this.index += 4;
      return { value: null };
    }
    return this.parseNumber();
  }

  private parseObject(): ParsedValue {
    this.expect('{');
    const result = Object.create(null) as Record<string, unknown>;
    const duplicates = new Set<string>();
    const numbers = new Map<string, string>();
    metadata.set(result, { duplicates, numbers });
    this.skipWhitespace();
    if (this.consume('}')) return { value: result };

    while (this.index < this.source.length) {
      this.skipWhitespace();
      if (this.source[this.index] !== '"') throw this.error();
      const key = this.parseString();
      this.skipWhitespace();
      this.expect(':');
      const parsed = this.parseValue();
      if (Object.hasOwn(result, key)) duplicates.add(key);
      result[key] = parsed.value;
      if (parsed.number !== undefined) numbers.set(key, parsed.number);
      this.skipWhitespace();
      if (this.consume('}')) return { value: result };
      this.expect(',');
    }
    throw this.error();
  }

  private parseArray(): ParsedValue {
    this.expect('[');
    const result: unknown[] = [];
    const numbers = new Map<string, string>();
    metadata.set(result, { duplicates: new Set(), numbers });
    this.skipWhitespace();
    if (this.consume(']')) return { value: result };

    while (this.index < this.source.length) {
      const parsed = this.parseValue();
      if (parsed.number !== undefined) numbers.set(String(result.length), parsed.number);
      result.push(parsed.value);
      this.skipWhitespace();
      if (this.consume(']')) return { value: result };
      this.expect(',');
    }
    throw this.error();
  }

  private parseString(): string {
    this.expect('"');
    let result = '';
    while (this.index < this.source.length) {
      const character = this.source[this.index] ?? '';
      const code = character.charCodeAt(0);
      if (character === '"') {
        this.index += 1;
        return result;
      }
      if (code <= 0x1f) throw this.error();
      if (character === '\\') {
        this.index += 1;
        const escaped = this.source[this.index];
        this.index += 1;
        const simple: Record<string, string> = {
          '"': '"',
          '\\': '\\',
          '/': '/',
          b: '\b',
          f: '\f',
          n: '\n',
          r: '\r',
          t: '\t',
        };
        if (escaped === 'u') {
          const first = this.readHexCodeUnit();
          if (isHighSurrogate(first)) {
            if (this.source[this.index] !== '\\' || this.source[this.index + 1] !== 'u') {
              throw this.error();
            }
            this.index += 2;
            const second = this.readHexCodeUnit();
            if (!isLowSurrogate(second)) throw this.error();
            result += String.fromCharCode(first, second);
          } else {
            if (isLowSurrogate(first)) throw this.error();
            result += String.fromCharCode(first);
          }
        } else if (escaped !== undefined && Object.hasOwn(simple, escaped)) {
          result += simple[escaped];
        } else {
          throw this.error();
        }
        continue;
      }
      if (isHighSurrogate(code)) {
        const next = this.source.charCodeAt(this.index + 1);
        if (!isLowSurrogate(next)) throw this.error();
        result += character + this.source[this.index + 1];
        this.index += 2;
        continue;
      }
      if (isLowSurrogate(code)) throw this.error();
      result += character;
      this.index += 1;
    }
    throw this.error();
  }

  private readHexCodeUnit(): number {
    const raw = this.source.slice(this.index, this.index + 4);
    if (!/^[0-9A-Fa-f]{4}$/u.test(raw)) throw this.error();
    this.index += 4;
    return Number.parseInt(raw, 16);
  }

  private parseNumber(): ParsedValue {
    const match = /^-?(?:0|[1-9]\d*)(?:\.\d+)?(?:[eE][+-]?\d+)?/u.exec(
      this.source.slice(this.index),
    );
    if (match === null) throw this.error();
    const raw = match[0];
    this.index += raw.length;
    const value = Number(raw);
    if (!Number.isFinite(value)) throw this.error();
    return { value, number: raw };
  }
}

export function parseMockJson(source: string): unknown {
  return new MockJsonParser(source).parse();
}
