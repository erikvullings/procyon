/** A 3D model (task 0520). The renderer is a separate chunk, fetched on first use. */
import m, { type FactoryComponent } from 'mithril';
import { t } from '../../../i18n';
import { checkModel, ModelError, type ModelFormat } from './model-guard';

export interface ModelViewAttrs {
  readonly format: ModelFormat;
  readonly bytes: Uint8Array;
}

export const ModelView: FactoryComponent<ModelViewAttrs> = ({ attrs: { format, bytes } }) => {
  let summary: { triangles: number; vertices: number; external: boolean } | undefined;
  let failure: 'unreadable' | 'tooComplex' | undefined;
  let drawn = true;
  let removed = false;
  let release: (() => void) | undefined;

  async function show(host: HTMLElement): Promise<void> {
    try {
      const { external } = checkModel(format, bytes);
      const { loadModel, drawModel, disposeObject } = await import('./model-scene');
      const model = await loadModel(format, bytes);
      if (removed) return disposeObject(model.object);
      summary = { triangles: model.triangles, vertices: model.vertices, external };
      const stop = drawModel(host, model.object);
      drawn = stop !== undefined;
      release = () => {
        stop?.();
        disposeObject(model.object);
      };
    } catch (error: unknown) {
      failure = error instanceof ModelError ? error.reason : 'unreadable';
    }
    m.redraw();
  }

  return {
    onremove: () => {
      removed = true;
      release?.();
    },
    view: () => [
      failure === undefined
        ? undefined
        : m(
            'p.fm-document-warning',
            t('documentPreview', failure === 'tooComplex' ? 'modelTooComplex' : 'modelUnreadable'),
          ),
      summary === undefined
        ? undefined
        : [
            m(
              'p.fm-document-note',
              t('documentPreview', 'modelSummary', {
                triangles: summary.triangles,
                vertices: summary.vertices,
              }),
            ),
            summary.external
              ? m('p.fm-document-note', t('documentPreview', 'modelExternal'))
              : undefined,
            drawn ? undefined : m('p.fm-document-note', t('documentPreview', 'modelNotDrawn')),
          ],
      m('.fm-model-canvas', {
        oncreate: ({ dom }) => void show(dom as HTMLElement),
      }),
    ],
  };
};
