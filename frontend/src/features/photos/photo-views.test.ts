import m from 'mithril';
import { afterEach, describe, expect, it, vi } from 'vitest';
import { MockFileManagerClient } from '../../api/client/mock-file-manager-client';
import type { PhotoRecord } from '../../models';
import { INITIAL_PHOTO_ANNOTATION_STATE } from './photo-annotation-state';
import { PhotoAnnotationView } from './photo-annotation-view';
import { PhotoRecordSection, PhotoRecordView } from './photo-record-view';
import { PhotoSearchPanel } from './photo-search-panel';

const roots: HTMLElement[] = [];
afterEach(() => {
  for (const root of roots) {
    m.mount(root, null);
    root.remove();
  }
  roots.length = 0;
});

function mount(vnode: () => m.Children): HTMLElement {
  const root = document.createElement('div');
  document.body.appendChild(root);
  roots.push(root);
  m.mount(root, { view: vnode });
  m.redraw.sync();
  return root;
}

const flush = async () => {
  await new Promise((resolve) => setTimeout(resolve, 0));
  await new Promise((resolve) => setTimeout(resolve, 0));
};

describe('photo annotation view', () => {
  it('explains the unavailable stage and offers a confirmation after the estimate', async () => {
    const client = new MockFileManagerClient({ latencyMs: 0 });
    const estimate = await client.estimatePhotoJob({ providerId: 'mock', uri: 'mock:///p' });
    const onConfirm = vi.fn();
    mount(() =>
      m(PhotoAnnotationView, {
        state: { ...INITIAL_PHOTO_ANNOTATION_STATE, phase: 'confirm', estimate, visible: true },
        onConfirm,
        onCancel: vi.fn(),
        onClose: vi.fn(),
      }),
    );
    expect(document.body.querySelector('.photo-annotation__unavailable')?.textContent).toContain(
      'Gemma',
    );
    document.body.querySelector<HTMLButtonElement>('.photo-annotation__start')?.click();
    expect(onConfirm).toHaveBeenCalledOnce();
  });

  it('puts Cancel and Start in the modal footer once the estimate is ready', async () => {
    const client = new MockFileManagerClient({ latencyMs: 0 });
    const estimate = await client.estimatePhotoJob(
      { providerId: 'mock', uri: 'mock:///p' },
      { captions: false },
    );
    const onConfirm = vi.fn();
    const onClose = vi.fn();
    mount(() =>
      m(PhotoAnnotationView, {
        state: { ...INITIAL_PHOTO_ANNOTATION_STATE, phase: 'confirm', estimate, visible: true },
        onConfirm,
        onToggleCaptions: vi.fn(),
        onCancel: vi.fn(),
        onClose,
      }),
    );
    const start = document.body.querySelector<HTMLButtonElement>('.photo-annotation__start');
    const cancel = document.body.querySelector<HTMLButtonElement>(
      '.photo-annotation__cancel-start',
    );
    expect(start?.textContent).toBe('Start annotating');
    expect(cancel?.textContent).toBe('Cancel');
    start?.click();
    expect(onConfirm).toHaveBeenCalledOnce();
    cancel?.click();
    expect(onClose).toHaveBeenCalledOnce();
  });

  it('runs a job in the background from the running footer, leaving the job going', () => {
    const onClose = vi.fn();
    const onCancel = vi.fn();
    mount(() =>
      m(PhotoAnnotationView, {
        state: { ...INITIAL_PHOTO_ANNOTATION_STATE, phase: 'running', visible: true },
        onConfirm: vi.fn(),
        onToggleCaptions: vi.fn(),
        onCancel,
        onClose,
      }),
    );
    document.body.querySelector<HTMLButtonElement>('.photo-annotation__background')?.click();
    expect(onClose).toHaveBeenCalledOnce();
    expect(onCancel).not.toHaveBeenCalled();
    document.body.querySelector<HTMLButtonElement>('.photo-annotation__cancel')?.click();
    expect(onCancel).toHaveBeenCalledOnce();
  });

  it('closes a finished job with an explicit done button', () => {
    const onClose = vi.fn();
    mount(() =>
      m(PhotoAnnotationView, {
        state: { ...INITIAL_PHOTO_ANNOTATION_STATE, phase: 'finished', visible: true },
        onConfirm: vi.fn(),
        onToggleCaptions: vi.fn(),
        onCancel: vi.fn(),
        onClose,
      }),
    );
    const done = document.body.querySelector<HTMLButtonElement>('.photo-annotation__done');
    expect(done?.textContent).toBe('Done');
    done?.click();
    expect(onClose).toHaveBeenCalledOnce();
  });

  it('offers the captions option as a visible tick box, without announcing a missing vision model', async () => {
    const client = new MockFileManagerClient({ latencyMs: 0 });
    const estimate = await client.estimatePhotoJob(
      { providerId: 'mock', uri: 'mock:///p' },
      { captions: true },
    );
    const onToggleCaptions = vi.fn();
    mount(() =>
      m(PhotoAnnotationView, {
        state: { ...INITIAL_PHOTO_ANNOTATION_STATE, phase: 'confirm', estimate, visible: true },
        onConfirm: vi.fn(),
        onToggleCaptions,
        onCancel: vi.fn(),
        onClose: vi.fn(),
      }),
    );
    const box = document.body.querySelector<HTMLElement>(
      '.photo-annotation__captions-option [role="checkbox"]',
    );
    expect(box?.getAttribute('aria-checked')).toBe('false');
    box?.click();
    expect(onToggleCaptions).toHaveBeenCalledWith(true);
    expect(
      document.body.querySelector('.photo-annotation__unavailable')?.textContent ?? '',
    ).not.toContain('vision');

    const jobId = await client.startPhotoJob(
      { providerId: 'mock', uri: 'mock:///p' },
      { captions: true },
    );
    const progress = await client.getPhotoJob(jobId);
    mount(() =>
      m(PhotoAnnotationView, {
        state: {
          ...INITIAL_PHOTO_ANNOTATION_STATE,
          visible: true,
          phase: 'running',
          progress,
          captions: true,
        },
        onConfirm: vi.fn(),
        onCancel: vi.fn(),
        onClose: vi.fn(),
      }),
    );
    expect(document.body.querySelector('.photo-annotation__captions')?.textContent).toContain(
      String(progress.captionsPending),
    );
  });

  it('shows imported versus generated counts, rate and failures while running', async () => {
    const client = new MockFileManagerClient({ latencyMs: 0 });
    const progress = await client.getPhotoJob(
      await client.startPhotoJob({ providerId: 'mock', uri: 'mock:///p' }),
    );
    mount(() =>
      m(PhotoAnnotationView, {
        state: {
          ...INITIAL_PHOTO_ANNOTATION_STATE,
          visible: true,
          phase: 'running',
          progress,
          failuresTotal: 1,
          failures: [
            {
              location: { providerId: 'mock', uri: 'mock:///p/a.jpg' },
              message: 'bad',
              stage: 'xmp',
            },
          ],
        },
        onConfirm: vi.fn(),
        onCancel: vi.fn(),
        onClose: vi.fn(),
      }),
    );
    expect(document.body.querySelector('.photo-annotation__imported')?.textContent).toContain(
      'XMP',
    );
    expect(document.body.textContent).toContain('1800');
    expect(document.body.querySelector('.photo-annotation__failures li')?.textContent).toContain(
      'a.jpg',
    );
    expect(document.body.querySelector('.photo-annotation__cancel')).not.toBeNull();
  });
});

describe('photo record view', () => {
  const record: PhotoRecord = {
    location: { providerId: 'mock', uri: 'mock:///p/a.jpg' },
    description: { value: 'A beach', source: 'generated' },
    tags: [{ value: 'sea', source: 'xmp' }],
    hierarchicalTags: [],
    persons: [{ value: 'Alex', source: 'xmp' }],
    faces: [],
  };

  it('lists every tag on one plain line, without provenance badges', () => {
    mount(() => m(PhotoRecordView, { record }));
    expect(document.body.querySelectorAll('.fm-photo-source')).toHaveLength(0);
    expect(document.body.textContent).toContain(record.tags.map((tag) => tag.value).join(', '));
  });

  it('links a reused caption to its source and offers to replace it', () => {
    const source = { providerId: 'mock', uri: 'mock:///p/first.jpg' };
    const reused: PhotoRecord = {
      ...record,
      tags: [{ value: 'beach', source: 'generated' }],
      tagOrigins: [{ tag: 'beach', method: 'zeroShot', score: 0.412 }],
      descriptionOrigin: { method: 'reused', from: source },
    };
    const opened = vi.fn();
    const replace = vi.fn();
    mount(() =>
      m(PhotoRecordView, { record: reused, onOpenPhoto: opened, onReplaceCaption: replace }),
    );

    (document.body.querySelector('.fm-photo-record__source') as HTMLElement).click();
    (document.body.querySelector('.fm-photo-record__replace') as HTMLElement).click();
    expect(opened).toHaveBeenCalledWith(source);
    expect(replace).toHaveBeenCalledOnce();
  });

  it('loads the record of the photo and hides itself when there is none', async () => {
    const present = mount(() =>
      m(PhotoRecordSection, {
        client: { getPhotoRecord: async () => record },
        location: record.location,
      }),
    );
    await flush();
    m.redraw.sync();
    expect(present.querySelector('.fm-photo-record')).not.toBeNull();
    const absent = mount(() =>
      m(PhotoRecordSection, {
        client: { getPhotoRecord: async () => undefined },
        location: record.location,
      }),
    );
    await flush();
    expect(absent.querySelector('.fm-photo-record')).toBeNull();
  });
});

describe('photo search panel', () => {
  it('shows a typed rejection instead of results', async () => {
    const client = Object.assign(new MockFileManagerClient({ latencyMs: 0 }), {});
    vi.spyOn(client, 'searchPhotos').mockRejectedValue(new Error('unavailable'));
    mount(() => m(PhotoSearchPanel, { client }));
    const input = document.body.querySelector('input') as HTMLInputElement;
    input.value = 'beach';
    input.dispatchEvent(new Event('input'));
    input.dispatchEvent(new KeyboardEvent('keydown', { key: 'Enter' }));
    await flush();
    m.redraw.sync();
    expect(document.body.querySelector('[role="alert"]')).not.toBeNull();
    expect(document.body.querySelector('.fm-photo-hit')).toBeNull();
  });

  it('searches photos of a person and opens the clicked photo', async () => {
    const client = new MockFileManagerClient({ latencyMs: 0 });
    await client.enableFaces({ pack: 'default' });
    await client.installFaces();
    await client.nameFaceCluster(1, 'Anna');
    const ofPerson = vi.spyOn(client, 'searchPhotosOfPerson');
    const byDescription = vi.spyOn(client, 'searchPhotos');
    const onOpen = vi.fn();
    mount(() => m(PhotoSearchPanel, { client, onOpen }));
    document.body.querySelector<HTMLButtonElement>('.fm-photo-search__mode-person')?.click();
    await flush();
    m.redraw.sync();
    const input = document.body.querySelector('input') as HTMLInputElement;
    input.value = 'Anna';
    input.dispatchEvent(new Event('input'));
    input.dispatchEvent(new KeyboardEvent('keydown', { key: 'Enter' }));
    await flush();
    m.redraw.sync();
    expect(ofPerson).toHaveBeenCalledWith('Anna', 60);
    expect(byDescription).not.toHaveBeenCalled();
    const hits = document.body.querySelectorAll('.fm-photo-hit__button');
    expect(hits).toHaveLength(2);
    (hits[0] as HTMLButtonElement).click();
    expect(onOpen).toHaveBeenCalledWith({ providerId: 'mock', uri: 'mock:///photos/mock-1.jpg' });
  });

  it('explains that people search needs face recognition when it is off', async () => {
    const client = new MockFileManagerClient({ latencyMs: 0 });
    mount(() => m(PhotoSearchPanel, { client }));
    document.body.querySelector<HTMLButtonElement>('.fm-photo-search__mode-person')?.click();
    await flush();
    m.redraw.sync();
    expect(
      document.body.querySelector('.fm-photo-search__faces-unavailable')?.textContent,
    ).toContain('Face recognition');
  });

  it('lists the people in the photo as plain names', () => {
    const record: PhotoRecord = {
      persons: [
        { value: 'Bo', source: 'xmp' },
        { value: 'Anna', source: 'generated' },
      ],
      tags: [],
    } as unknown as PhotoRecord;
    mount(() => m(PhotoRecordView, { record }));
    expect(document.body.textContent).toContain('Bo, Anna');
  });
});
