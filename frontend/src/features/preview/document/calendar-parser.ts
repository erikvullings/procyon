/**
 * Events and contacts from iCalendar (`.ics`) and vCard (`.vcf`) text (task 0520). The input is
 * untrusted: one pass over the lines, with a cap on the number of items and values.
 */

export const MAX_CALENDAR_ITEMS = 2000;
const MAX_VALUES_PER_ITEM = 50;

export interface CalendarDate {
  /** `YYYY-MM-DD`, with ` HH:MM` unless it is a whole day. */
  readonly text: string;
  /** Set for times in UTC, so the view can show them in local time. */
  readonly utc?: Date;
  readonly timeZone?: string;
}

export interface CalendarEvent {
  readonly title: string;
  readonly start?: CalendarDate;
  readonly end?: CalendarDate;
  readonly location?: string;
  readonly description?: string;
}

export interface Contact {
  readonly name: string;
  readonly organisation?: string;
  readonly phones: readonly string[];
  readonly emails: readonly string[];
}

export interface CalendarDocumentData {
  readonly events: readonly CalendarEvent[];
  readonly contacts: readonly Contact[];
  readonly truncated: boolean;
}

interface Property {
  readonly name: string;
  readonly params: ReadonlyMap<string, string>;
  readonly value: string;
}

/** Joins folded lines (a leading space or tab) and vCard 2.1 quoted-printable continuations. */
function unfold(text: string): string[] {
  const lines: string[][] = [];
  let softBreak = false;
  // Read off each logical line's first physical line, once: testing it again for every
  // continuation is quadratic.
  let quotedPrintable = false;
  for (const raw of text.split(/\r\n|\r|\n/)) {
    let current = lines.at(-1);
    let part = raw;
    if (!softBreak) {
      if (current !== undefined && (raw.startsWith(' ') || raw.startsWith('\t')))
        part = raw.slice(1);
      else {
        current = undefined;
        quotedPrintable = /;(ENCODING=)?QUOTED-PRINTABLE[;:]/i.test(raw);
      }
    }
    softBreak = quotedPrintable && raw.endsWith('=');
    if (softBreak) part = part.slice(0, -1);
    if (current === undefined) lines.push([part]);
    else current.push(part);
  }
  return lines.map((parts) => parts.join(''));
}

/** `NAME;PARAM=value;PARAM="a:b":value`, with an optional `group.` before the name. */
function parseProperty(line: string): Property | undefined {
  let quoted = false;
  let colon = -1;
  const cuts: number[] = [];
  for (let index = 0; index < line.length; index += 1) {
    const char = line[index];
    if (char === '"') quoted = !quoted;
    else if (!quoted && char === ';') cuts.push(index);
    else if (!quoted && char === ':') {
      colon = index;
      break;
    }
  }
  if (colon < 0) return undefined;
  const parts = [...cuts, colon].map((end, index) =>
    line.slice(index === 0 ? 0 : (cuts[index - 1] as number) + 1, end),
  );
  const name = (parts[0] ?? '').split('.').pop()?.toUpperCase() ?? '';
  const params = new Map<string, string>();
  for (const part of parts.slice(1)) {
    const equals = part.indexOf('=');
    // vCard 2.1 writes bare values such as `QUOTED-PRINTABLE`.
    if (equals < 0) params.set(part.toUpperCase(), '');
    else
      params.set(part.slice(0, equals).toUpperCase(), part.slice(equals + 1).replace(/^"|"$/g, ''));
  }
  return { name, params, value: line.slice(colon + 1) };
}

function decodeQuotedPrintable(value: string, charset: string | undefined): string {
  const bytes: number[] = [];
  const encoder = new TextEncoder();
  for (const token of value.match(/=[0-9A-Fa-f]{2}|[^=]+|=/g) ?? []) {
    if (token.length === 3 && token.startsWith('='))
      bytes.push(Number.parseInt(token.slice(1), 16));
    // Not `push(...)`: a long run overflows the argument limit.
    else for (const byte of encoder.encode(token)) bytes.push(byte);
  }
  try {
    return new TextDecoder(charset ?? 'utf-8').decode(new Uint8Array(bytes));
  } catch {
    return new TextDecoder().decode(new Uint8Array(bytes));
  }
}

function rawValue(property: Property): string {
  const encoding = property.params.get('ENCODING')?.toUpperCase();
  return encoding === 'QUOTED-PRINTABLE' || property.params.has('QUOTED-PRINTABLE')
    ? decodeQuotedPrintable(property.value, property.params.get('CHARSET'))
    : property.value;
}

/** Splits on unescaped `;` (structured values) and removes the backslash escapes. */
function components(property: Property): string[] {
  const parts: string[] = [];
  let current = '';
  for (const token of rawValue(property).match(/\\.|;|[^\\;]+|\\/g) ?? []) {
    if (token === ';') {
      parts.push(current);
      current = '';
    } else if (token.length === 2 && token.startsWith('\\')) {
      const escaped = token.charAt(1);
      current += escaped === 'n' || escaped === 'N' ? '\n' : escaped;
    } else current += token;
  }
  parts.push(current);
  return parts;
}

const textValue = (property: Property): string => components(property).join(';').trim();

function calendarDate(property: Property): CalendarDate | undefined {
  const match = /^(\d{4})(\d{2})(\d{2})(?:T(\d{2})(\d{2})(\d{2})?(Z)?)?/.exec(
    property.value.trim(),
  );
  if (match === null) return undefined;
  const [, year, month, day, hour, minute, second, zulu] = match;
  const date = `${year}-${month}-${day}`;
  if (hour === undefined) return { text: date };
  const text = `${date} ${hour}:${minute}`;
  if (zulu !== undefined) {
    const utc = new Date(`${date}T${hour}:${minute}:${second ?? '00'}Z`);
    return Number.isNaN(utc.getTime()) ? { text } : { text, utc };
  }
  const timeZone = property.params.get('TZID');
  return timeZone === undefined ? { text } : { text, timeZone };
}

type Draft = Map<string, Property[]>;

function event(draft: Draft): CalendarEvent {
  const first = (name: string): Property | undefined => draft.get(name)?.[0];
  const optional = (name: string): string | undefined => {
    const property = first(name);
    return property === undefined ? undefined : textValue(property) || undefined;
  };
  const date = (name: string): CalendarDate | undefined => {
    const property = first(name);
    return property === undefined ? undefined : calendarDate(property);
  };
  const start = date('DTSTART');
  const end = date('DTEND');
  const location = optional('LOCATION');
  const description = optional('DESCRIPTION');
  return {
    title: optional('SUMMARY') ?? '',
    ...(start === undefined ? {} : { start }),
    ...(end === undefined ? {} : { end }),
    ...(location === undefined ? {} : { location }),
    ...(description === undefined ? {} : { description }),
  };
}

function contact(draft: Draft): Contact {
  const values = (name: string): string[] =>
    (draft.get(name) ?? []).map(textValue).filter((value) => value !== '');
  const full = values('FN')[0];
  const structured = draft.get('N')?.[0];
  // `N` is family;given;additional;prefix;suffix.
  const [family = '', given = '', additional = '', prefix = '', suffix = ''] =
    structured === undefined ? [] : components(structured);
  const organisation = draft.get('ORG')?.[0];
  const organisationName =
    organisation === undefined ? '' : components(organisation).filter(Boolean).join(', ');
  return {
    name: full ?? [prefix, given, additional, family, suffix].filter(Boolean).join(' '),
    ...(organisationName === '' ? {} : { organisation: organisationName }),
    phones: values('TEL').map((value) => value.replace(/^tel:/i, '')),
    emails: values('EMAIL'),
  };
}

export function parseCalendarText(text: string): CalendarDocumentData {
  const events: CalendarEvent[] = [];
  const contacts: Contact[] = [];
  let truncated = false;
  let draft: Draft | undefined;
  let kind = '';
  /** Components inside the current one, such as an event's alarm, are skipped. */
  let nested = 0;
  for (const line of unfold(text.replace(/^\uFEFF/, ''))) {
    const property = parseProperty(line);
    if (property === undefined) continue;
    const value = property.value.trim().toUpperCase();
    if (property.name === 'BEGIN') {
      if (draft !== undefined) nested += 1;
      else if (value === 'VEVENT' || value === 'VCARD') {
        draft = new Map();
        kind = value;
      }
    } else if (property.name === 'END' && draft !== undefined) {
      if (nested > 0) nested -= 1;
      else if (value === kind) {
        if (events.length + contacts.length >= MAX_CALENDAR_ITEMS) truncated = true;
        else if (kind === 'VEVENT') events.push(event(draft));
        else contacts.push(contact(draft));
        draft = undefined;
      }
    } else if (draft !== undefined && nested === 0) {
      const values = draft.get(property.name);
      if (values === undefined) draft.set(property.name, [property]);
      else if (values.length < MAX_VALUES_PER_ITEM) values.push(property);
    }
  }
  return { events, contacts, truncated };
}
