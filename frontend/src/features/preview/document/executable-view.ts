/** What an executable, `.app` or `.apk` is (task 0520). Signatures are reported, not checked. */
import m from 'mithril';
import { t } from '../../../i18n';
import { formatBytes } from '../../../i18n/format';
import type { ExecutableArchitecture, ExecutableInfo } from '../../../models';

const FIELD_KEYS = {
  name: 'exeName',
  identifier: 'exeIdentifier',
  version: 'exeVersion',
  build: 'exeBuild',
  company: 'exeCompany',
  description: 'exeDescription',
  copyright: 'exeCopyright',
  minimumSystem: 'exeMinimumSystem',
  targetSystem: 'exeTargetSystem',
  subsystem: 'exeSubsystem',
} as const;

const KIND_KEYS = {
  executable: 'exeKindExecutable',
  library: 'exeKindLibrary',
  object: 'exeKindObject',
} as const;

function fact(label: string, value: m.Children): m.Children {
  return [m('dt', label), m('dd', value)];
}

function signature(signed: boolean | null | undefined): m.Children {
  return signed == null
    ? undefined
    : fact(
        t('documentPreview', 'exeSignature'),
        t('documentPreview', signed ? 'exeSigned' : 'exeUnsigned'),
      );
}

function architectureCard(architecture: ExecutableArchitecture): m.Children {
  return m('section.fm-document-card', [
    m('h3', `${architecture.name} (${architecture.bits} bit)`),
    m('dl.fm-document-facts', [
      architecture.entry == null
        ? undefined
        : fact(t('documentPreview', 'exeEntry'), m('code', architecture.entry)),
      signature(architecture.signed),
    ]),
    architecture.sections.length === 0
      ? undefined
      : m('details', [
          m('summary', `${t('documentPreview', 'exeSections')} (${architecture.sections.length})`),
          m(
            'ul',
            architecture.sections.map((section) =>
              m('li', `${section.name} (${formatBytes(section.size)})`),
            ),
          ),
        ]),
  ]);
}

export function renderExecutable(info: ExecutableInfo): m.Children {
  return [
    m('section.fm-document-card', [
      m('h3', info.format),
      m('dl.fm-document-facts', [
        info.kind == null
          ? undefined
          : fact(t('documentPreview', 'exeKind'), t('documentPreview', KIND_KEYS[info.kind])),
        info.facts.map(({ field, value }) => fact(t('documentPreview', FIELD_KEYS[field]), value)),
        signature(info.signed),
      ]),
    ]),
    info.architectures.map(architectureCard),
  ];
}
