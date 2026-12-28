/** Small files behind the mock directory entries of the document previews (task 0520). */

/** An original three-letter test font, also used by the Rust tests. */
const SPECIMEN_TTF =
  'AAEAAAAKAIAAAwAgT1MvMlSxXGEAAACsAAAAYGNtYXAAdgA8AAABDAAAADRnbHlmT/lroAAAAUAAAACUaGVhZGEKQ6IAAAHUAAAANmhoZWEFAgEyAAACDAAAACRobXR4CcQAAAAAAjAAAAAUbG9jYQAAAYwAAAJEAAAAGG1heHAABwAHAAACXAAAACBuYW1lEScovQAAAnwAAADwcG9zdP+fADIAAANsAAAAIAADAfQBkAAFAAACigK8AAAAjAKKArwAAAHgADIA+gAAAAAAAAAAAAAAAAAAAAEAAAAAAAAAAAAAAABQUkNZAEAAIABDAyD/OAAAAyAAyAAAAAEAAAAAAfQCvAAAACAAAQAAAAEAAwABAAAADAAEACgAAAAGAAQAAQACACAAQ///AAAAIABB////4f/BAAEAAAAAAAAAAQAyAAABwgK8AAMAAAEBAQEAMgAAAZAAAAAAArwAAP1EAAAAAQAUAAAB4AK8AAIAAAEBAQAUAOYA5gAAArz9RAAAAAABADIAAAHCArwABAAAAQEBAQEAMgAAAV4AMv/OAAACvAAA/qL+ogAAAQAyAAABwgK8AAQAAAEBAQEBAcL+cAAAAZD/BgAAAMgBLADI/qIAAAEAAAABAABaHCeXXw889QADA+gAAAAAAAAAAAAAAAAAAAAAABQAAAHgArwAAAAIAAIAAQAAAAAAAQAAAyD/OAAAAfQAAAAAAeAAAQAAAAAAAAAAAAAAAAAAAAUB9AAAAfQAAAH0AAAB9AAAAfQAAAAAAAAAAAAkAAAAJAAAAEQAAABsAAAAlAABAAAABQAFAAEAAAAAAAIAAAAAAAAAAAAAAAAAAAAAAAAABgBOAAMAAQQJAAEAGAAAAAMAAQQJAAIADgAYAAMAAQQJAAMAGAAmAAMAAQQJAAQAKAA+AAMAAQQJAAUAFgBmAAMAAQQJAAYAJgB8AFAAcgBvAGMAeQBvAG4AIABUAGUAcwB0AFIAZQBnAHUAbABhAHIAcAByAG8AYwB5AG8AbgAtAHQAZQBzAHQAUAByAG8AYwB5AG8AbgAgAFQAZQBzAHQAIABSAGUAZwB1AGwAYQByAFYAZQByAHMAaQBvAG4AIAAxAC4AMABQAHIAbwBjAHkAbwBuAFQAZQBzAHQALQBSAGUAZwB1AGwAYQByAAMAAAAAAAD/nAAyAAAAAAAAAAAAAAAAAAAAAAAAAAA=';

const CERTIFICATE_PEM = `-----BEGIN CERTIFICATE-----
MIIDXTCCAkWgAwIBAgICEjQwDQYJKoZIhvcNAQELBQAwMjEZMBcGA1UEAwwQc3Bl
Y2ltZW4uZXhhbXBsZTEVMBMGA1UECgwMUHJvY3lvbiBUZXN0MB4XDTI2MTIyODE2
NDk1MloXDTM2MTIyNTE2NDk1MlowMjEZMBcGA1UEAwwQc3BlY2ltZW4uZXhhbXBs
ZTEVMBMGA1UECgwMUHJvY3lvbiBUZXN0MIIBIjANBgkqhkiG9w0BAQEFAAOCAQ8A
MIIBCgKCAQEA0UJYiNhYiJPICt5EpPXYONBC9LXS0jSYQuTvzbCyRkcCPwovzYoY
9W6q0et4JgxdG9TxSBEq6cUVZuZ7c78H+t6Y3VWGS/67Jo3K8R8RgV7nZhFiUKGi
txu5NSWQ6NzbKvgRzMDKOkZnY9PLQOJpDD5T5srX7OLzySwjD/0pZlJ+Jc3gKdGE
2otra+q6OJsmDKqJpylu8O1sRa3ztQZkZIay1XOUuJodYiyipHjs6ttSsYDCl5bK
oqdDGyMWvOpMAajgAmMBTg5kSNfmxG9Rw6XSAygL3mJAGeg8mYSPXgmgxFyTVZfb
8xrhsuD2T6Mr2h5QuDc+iBV4ZDFroACfRQIDAQABo30wezAdBgNVHQ4EFgQUu4pf
2h9RZFmmqkcII+PfDYFfJRMwDwYDVR0TAQH/BAUwAwEB/zBJBgNVHREEQjBAghBz
cGVjaW1lbi5leGFtcGxlghR3d3cuc3BlY2ltZW4uZXhhbXBsZYcEfwAAAYEQdGVz
dEBleGFtcGxlLmNvbTANBgkqhkiG9w0BAQsFAAOCAQEAz13T6YDN+bGD1mYepVKc
DcQ+yxatZKG0NdWNTurdtsP68u06b1aZnz6ZAx0mN5oaBnyHXD0UDZrTPxlt8o9U
nlMG537OoB5RbSJcLDiXYh47elCeVssL95rBVqbfE64DO6O63E0W9skM0cdOAdKi
UkQbZYrDbDK8+Na7tIwJTLXI5H+DShFJKJbhCQU/TVt87OyyA3YKf42jG2IjeFaI
Q3R9KTZSZFcsLoloPqhOIfPjzvNzMtPH/vEN6YJkwcgqrWE4QVDiuq8bRBgZMalO
rieW8nxd5J5YJwRWzPMURXOczpgbKy+3OqAyCGb+RGG8qlYboHqPxHea0NVtQoGZ
ew==
-----END CERTIFICATE-----
`;

const CALENDAR = [
  'BEGIN:VCALENDAR',
  'VERSION:2.0',
  'BEGIN:VEVENT',
  'SUMMARY:Planning',
  'DTSTART:20270105T090000Z',
  'DTEND:20270105T100000Z',
  'LOCATION:Room 4',
  'END:VEVENT',
  'END:VCALENDAR',
].join('\r\n');

const CONTACTS = [
  'BEGIN:VCARD',
  'VERSION:3.0',
  'FN:Ada Lovelace',
  'TEL:+44 20 7946 0000',
  'EMAIL:ada@example.com',
  'END:VCARD',
].join('\r\n');

const NOTEBOOK = JSON.stringify({
  nbformat: 4,
  nbformat_minor: 5,
  metadata: { language_info: { name: 'python', file_extension: '.py' } },
  cells: [
    {
      cell_type: 'markdown',
      metadata: {},
      source: [
        '# Specimen notebook\n',
        '![tracker](https://example.com/pixel.png) [site](https://example.com/)',
      ],
    },
    {
      cell_type: 'code',
      execution_count: 1,
      metadata: {},
      source: ['print("hello")\n', '2 + 2'],
      outputs: [
        { output_type: 'stream', name: 'stdout', text: ['hello\n'] },
        {
          output_type: 'display_data',
          metadata: {},
          data: {
            'image/png':
              'iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mNk+M9QDwADhgGAWjR9awAAAABJRU5ErkJggg==',
          },
        },
        {
          output_type: 'execute_result',
          execution_count: 1,
          metadata: {},
          data: {
            'text/html': '<table><tr><td>four</td></tr></table><script>alert(1)</script>',
            'text/plain': '4',
          },
        },
      ],
    },
  ],
});

/** One triangle in each of the 3D formats that are text. */
const STL = `solid specimen
facet normal 0 0 1
outer loop
vertex 0 0 0
vertex 1 0 0
vertex 0 1 0
endloop
endfacet
endsolid specimen
`;
const OBJ = 'v 0 0 0\nv 1 0 0\nv 0 1 0\nf 1 2 3\n';
const GLTF = JSON.stringify({
  asset: { version: '2.0' },
  scene: 0,
  scenes: [{ nodes: [0] }],
  nodes: [{ mesh: 0 }],
  meshes: [{ primitives: [{ attributes: { POSITION: 0 } }] }],
  buffers: [
    {
      byteLength: 36,
      uri: 'data:application/octet-stream;base64,AAAAAAAAAAAAAAAAAACAPwAAAAAAAAAAAAAAAAAAgD8AAAAA',
    },
  ],
  bufferViews: [{ buffer: 0, byteLength: 36 }],
  accessors: [
    { bufferView: 0, componentType: 5126, count: 3, type: 'VEC3', min: [0, 0, 0], max: [1, 1, 0] },
  ],
});

const TEXT_FIXTURES: Readonly<Record<string, string>> = {
  'Work-certificate.pem': CERTIFICATE_PEM,
  'Work-calendar.ics': CALENDAR,
  'Work-contacts.vcf': CONTACTS,
  'Workbook.ipynb': NOTEBOOK,
  'Work-part.stl': STL,
  'Work-shape.obj': OBJ,
  'Work-scene.gltf': GLTF,
};

function fromBase64(text: string): Uint8Array {
  return Uint8Array.from(atob(text), (char) => char.charCodeAt(0));
}

export function mockDocumentContent(uri: string): Uint8Array | undefined {
  if (uri.endsWith('/Wordmark.ttf')) return fromBase64(SPECIMEN_TTF);
  const text = TEXT_FIXTURES[uri.slice(uri.lastIndexOf('/') + 1)];
  return text === undefined ? undefined : new TextEncoder().encode(text);
}
