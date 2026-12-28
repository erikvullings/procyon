import { describe, expect, it } from 'vitest';

import { MAX_CALENDAR_ITEMS, parseCalendarText } from './calendar-parser';

const ICS = [
  'BEGIN:VCALENDAR',
  'BEGIN:VEVENT',
  'SUMMARY:Planning\\, part 1',
  'DTSTART;TZID=Europe/Amsterdam:20270105T090000',
  'DTEND:20270105T100000Z',
  'LOCATION;ALTREP="http://example.com/a:b":Room ',
  ' 4',
  'DESCRIPTION:First line\\nsecond',
  'BEGIN:VALARM',
  'DESCRIPTION:Reminder',
  'END:VALARM',
  'END:VEVENT',
  'BEGIN:VEVENT',
  'DTSTART;VALUE=DATE:20270106',
  'END:VEVENT',
  'END:VCALENDAR',
].join('\r\n');

const VCF = [
  'BEGIN:VCARD',
  'VERSION:2.1',
  'N:Lovelace;Ada;;;',
  'ORG:Analytical Engines;Research',
  'item1.TEL;TYPE=cell:+31 6 1234',
  'EMAIL:ada@example.com',
  'END:VCARD',
  'BEGIN:VCARD',
  'FN;CHARSET=UTF-8;ENCODING=QUOTED-PRINTABLE:Zo=C3=AB =',
  'Jansen',
  'TEL:tel:+31201234567',
  'END:VCARD',
].join('\n');

describe('calendar and contact parsing', () => {
  it('reads events with folded, escaped and parameterised lines', () => {
    const { events, contacts, truncated } = parseCalendarText(ICS);
    expect(contacts).toEqual([]);
    expect(truncated).toBe(false);
    expect(events[0]).toEqual({
      title: 'Planning, part 1',
      start: { text: '2027-01-05 09:00', timeZone: 'Europe/Amsterdam' },
      end: { text: '2027-01-05 10:00', utc: new Date('2027-01-05T10:00:00Z') },
      location: 'Room 4',
      description: 'First line\nsecond',
    });
    expect(events[1]).toEqual({ title: '', start: { text: '2027-01-06' } });
  });

  it('reads contacts, including quoted-printable ones', () => {
    expect(parseCalendarText(VCF).contacts).toEqual([
      {
        name: 'Ada Lovelace',
        organisation: 'Analytical Engines, Research',
        phones: ['+31 6 1234'],
        emails: ['ada@example.com'],
      },
      { name: 'Zoë Jansen', phones: ['+31201234567'], emails: [] },
    ]);
  });

  it('caps the number of items and survives damaged input', () => {
    const many = 'BEGIN:VEVENT\nEND:VEVENT\n'.repeat(MAX_CALENDAR_ITEMS + 5);
    const parsed = parseCalendarText(many);
    expect(parsed.events).toHaveLength(MAX_CALENDAR_ITEMS);
    expect(parsed.truncated).toBe(true);
    for (const junk of ['', ':::', 'BEGIN:VCARD\nTEL;"unclosed', 'END:VCARD', ICS.slice(0, 90)]) {
      expect(() => parseCalendarText(junk)).not.toThrow();
    }
  });

  it('unfolds many quoted-printable continuations of a huge first line in linear time', () => {
    const card = [
      'BEGIN:VCARD',
      `FN;ENCODING=QUOTED-PRINTABLE:${'a'.repeat(2_000_000)}=`,
      ...Array<string>(20_000).fill('b='),
      'c',
      'END:VCARD',
    ].join('\n');
    const started = performance.now();
    const [contact] = parseCalendarText(card).contacts;
    expect(performance.now() - started).toBeLessThan(2000);
    expect(contact?.name).toHaveLength(2_020_001);
  });

  it('decodes a long quoted-printable run', () => {
    const card = `BEGIN:VCARD\nFN;QUOTED-PRINTABLE:${'a'.repeat(1_000_000)}=41\nEND:VCARD`;
    expect(parseCalendarText(card).contacts[0]?.name).toHaveLength(1_000_001);
  });
});
