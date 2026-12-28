import m, { type FactoryComponent } from 'mithril';
import type { RecipeClient } from '../../api/client/recipe-client';
import { LazyModalPanel } from '../../components/lazy-modal-panel';
import { errorText, t } from '../../i18n';
import type {
  ImagePreset,
  Location,
  Recipe,
  RecipePreview,
  RecipeRequest,
  RecipeRun,
  RecipeStep,
  RecipeStepType,
  RecipeTarget,
} from '../../models';
import { EMAIL_TRANSFORM } from '../image-batch/image-batch-form';
import {
  duplicateOf,
  exportRecipes,
  moveStep,
  needsConfirmation,
  newRecipe,
  newStep,
  promptNames,
  recipeProblem,
  STEP_TYPES,
} from './recipe-form';

export interface RecipesRequest {
  /** The selection, or the entry at the cursor. */
  readonly selection: Location[];
  readonly active?: Location;
  readonly opposite?: Location;
}

export interface RecipesDialogAttrs {
  readonly request: RecipesRequest | undefined;
  readonly client: RecipeClient;
  readonly imagePresets: readonly ImagePreset[];
  readonly onCopy: (text: string) => void;
  readonly onClose: () => void;
}

const POLL_MS = 500;

/** "Recipes" (task 0167): build, check and run sequences of file actions. */
export const RecipesDialog: FactoryComponent<RecipesDialogAttrs> = () => {
  let recipes: Recipe[] = [];
  let editing: Recipe | undefined;
  let checking: Recipe | undefined;
  let preview: RecipePreview | undefined;
  let run: RecipeRun | undefined;
  let folders: Record<string, string> = {};
  let importText: string | undefined;
  let failure: string | undefined;
  let shown: RecipesRequest | undefined;
  let timer: ReturnType<typeof setTimeout> | undefined;

  async function attempt(work: () => Promise<void>): Promise<void> {
    failure = undefined;
    try {
      await work();
    } catch (error) {
      failure = errorText(error);
    }
    m.redraw();
  }

  const reload = (client: RecipeClient): Promise<void> =>
    attempt(async () => {
      recipes = await client.listRecipes();
    });

  function reset(): void {
    editing = undefined;
    checking = undefined;
    preview = undefined;
    run = undefined;
    importText = undefined;
    failure = undefined;
    if (timer !== undefined) clearTimeout(timer);
  }

  function runRequest(attrs: RecipesDialogAttrs, recipe: Recipe): RecipeRequest | undefined {
    const request = attrs.request;
    if (request === undefined) return undefined;
    const provider = request.active?.providerId ?? request.selection[0]?.providerId;
    const chosen: Record<string, Location> = {};
    for (const name of promptNames(recipe)) {
      const uri = folders[name]?.trim();
      if (uri !== undefined && uri !== '' && provider !== undefined) {
        chosen[name] = { providerId: provider, uri };
      } else if (request.opposite !== undefined) {
        chosen[name] = request.opposite;
      }
    }
    return {
      recipeId: recipe.id,
      context: {
        selection: request.selection,
        ...(request.active === undefined ? {} : { active: request.active }),
        ...(request.opposite === undefined ? {} : { opposite: request.opposite }),
        folders: chosen,
      },
    };
  }

  const check = (attrs: RecipesDialogAttrs, recipe: Recipe): Promise<void> =>
    attempt(async () => {
      const request = runRequest(attrs, recipe);
      if (request === undefined) return;
      checking = recipe;
      preview = undefined;
      preview = await attrs.client.previewRecipe(request);
    });

  function watch(client: RecipeClient, id: string): void {
    timer = setTimeout(() => {
      void attempt(async () => {
        run = await client.getRecipeRun(id);
        if (run.state === 'running') watch(client, id);
      });
    }, POLL_MS);
  }

  const start = (attrs: RecipesDialogAttrs, recipe: Recipe): Promise<void> =>
    attempt(async () => {
      const request = runRequest(attrs, recipe);
      if (request === undefined) return;
      run = await attrs.client.runRecipe({ ...request, confirmed: needsConfirmation(recipe) });
      if (run.state === 'running') watch(attrs.client, run.id);
    });

  function select<T extends string>(
    value: T,
    options: readonly (readonly [T, string])[],
    onChange: (value: T) => void,
    label: string,
  ): m.Vnode {
    return m('label.fm-create-directory-field', [
      m('span', label),
      m(
        'select.browser-default',
        {
          // Set on the element too, so the "add a step" list returns to its prompt.
          value,
          onchange: (event: Event) =>
            onChange((event.currentTarget as HTMLSelectElement).value as T),
        },
        options.map(([option, text]) =>
          m('option', { value: option, selected: option === value }, text),
        ),
      ),
    ]);
  }

  function input(label: string, value: string, onInput: (value: string) => void): m.Vnode {
    return m('label.fm-create-directory-field', [
      m('span', label),
      m('input.browser-default', {
        type: 'text',
        value,
        oninput: (event: Event) => onInput((event.currentTarget as HTMLInputElement).value),
      }),
    ]);
  }

  function button(label: string, onclick: () => void, disabled = false): m.Vnode {
    return m('button.btn-flat', { type: 'button', disabled, onclick }, label);
  }

  function targetFields(
    attrs: RecipesDialogAttrs,
    target: RecipeTarget,
    change: (target: RecipeTarget) => void,
  ): m.Children {
    const bases = [
      ['sameFolder', t('recipes', 'sameFolder')],
      ['activePane', t('recipes', 'activePane')],
      ['oppositePane', t('recipes', 'oppositePane')],
      ['prompt', t('recipes', 'askFolder')],
      ['folder', t('recipes', 'fixedFolder')],
    ] as const;
    return [
      select(
        target.base.type,
        bases,
        (type) => {
          if (type === 'prompt') {
            change({ ...target, base: { type, name: t('recipes', 'folderName') } });
          } else if (type === 'folder') {
            const location = attrs.request?.active;
            if (location !== undefined) change({ ...target, base: { type, location } });
          } else {
            change({ ...target, base: { type } });
          }
        },
        t('recipes', 'destination'),
      ),
      target.base.type === 'folder' ? m('p.fm-geo-hint', target.base.location.uri) : undefined,
      target.base.type === 'prompt'
        ? input(t('recipes', 'folderName'), target.base.name, (name) =>
            change({ ...target, base: { type: 'prompt', name } }),
          )
        : undefined,
      input(t('recipes', 'subPath'), target.subPath ?? '', (subPath) =>
        change({ ...target, subPath }),
      ),
    ];
  }

  function stepFields(
    attrs: RecipesDialogAttrs,
    step: RecipeStep,
    change: (step: RecipeStep) => void,
  ): m.Children {
    switch (step.type) {
      case 'rename':
        return input(t('recipes', 'newName'), step.template, (template) =>
          change({ ...step, template }),
        );
      case 'compress':
        return input(t('recipes', 'archiveName'), step.name, (name) => change({ ...step, name }));
      case 'move':
      case 'copy':
        return targetFields(attrs, step.target, (target) => change({ ...step, target }));
      case 'transformImages': {
        const presets = [
          { name: t('imageBatch', 'emailPreset'), transform: EMAIL_TRANSFORM },
          ...attrs.imagePresets,
        ];
        const current = JSON.stringify(step.transform);
        const index = presets.findIndex((preset) => JSON.stringify(preset.transform) === current);
        return select(
          String(index),
          presets.map((preset, at) => [String(at), preset.name] as const),
          (chosen) => {
            const preset = presets[Number(chosen)];
            if (preset !== undefined) change({ ...step, transform: preset.transform });
          },
          t('imageBatch', 'preset'),
        );
      }
      case 'editPdf': {
        const kinds = [
          ['compress', t('pdfTools', 'compress')],
          ['split', t('pdfTools', 'split')],
          ['merge', t('pdfTools', 'merge')],
          ['imagesToPdf', t('pdfTools', 'imagesToPdf')],
        ] as const;
        return select(
          step.edit.action as (typeof kinds)[number][0],
          kinds,
          (action) =>
            change({
              ...step,
              edit:
                action === 'compress'
                  ? { action, compression: 'email' }
                  : action === 'split'
                    ? { action, every: 1 }
                    : { action },
            }),
          t('pdfTools', 'actionLabel'),
        );
      }
      case 'trash':
        return undefined;
    }
  }

  function editor(attrs: RecipesDialogAttrs, recipe: Recipe): m.Children {
    const change = (next: Recipe): void => {
      editing = next;
    };
    const problem = recipeProblem(recipe);
    return [
      input(t('recipes', 'name'), recipe.name, (name) => change({ ...recipe, name })),
      recipe.steps.map((step, index) =>
        m('fieldset.fm-recipe-step', { key: index }, [
          m('legend', `${index + 1}. ${t('recipes', `step_${step.type}`)}`),
          stepFields(attrs, step, (next) =>
            change({
              ...recipe,
              steps: recipe.steps.map((other, at) => (at === index ? next : other)),
            }),
          ),
          button('↑', () => change(moveStep(recipe, index, -1)), index === 0),
          button('↓', () => change(moveStep(recipe, index, 1)), index === recipe.steps.length - 1),
          button(t('recipes', 'removeStep'), () =>
            change({ ...recipe, steps: recipe.steps.filter((_, at) => at !== index) }),
          ),
        ]),
      ),
      select<RecipeStepType | ''>(
        '',
        [
          ['', t('recipes', 'addStep')],
          ...STEP_TYPES.map((type) => [type, t('recipes', `step_${type}`)] as const),
        ],
        (type) => {
          if (type !== '') change({ ...recipe, steps: [...recipe.steps, newStep(type)] });
        },
        t('recipes', 'steps'),
      ),
      m('p.fm-geo-hint', t('recipes', 'tokens')),
      select(
        recipe.conflictPolicy ?? 'ask',
        [
          ['ask', t('recipes', 'ask')],
          ['skip', t('recipes', 'skip')],
          ['renameNew', t('recipes', 'keepBoth')],
        ],
        (conflictPolicy) => change({ ...recipe, conflictPolicy }),
        t('recipes', 'nameTaken'),
      ),
      select(
        recipe.onFailure ?? 'stop',
        [
          ['stop', t('recipes', 'stop')],
          ['continue', t('recipes', 'continueOthers')],
        ],
        (onFailure) => change({ ...recipe, onFailure }),
        t('recipes', 'onFailure'),
      ),
      problem === undefined ? undefined : m('p.fm-field-error', t('recipes', problem)),
      button(
        t('recipes', 'save'),
        () => {
          void attempt(async () => {
            await attrs.client.saveRecipe(recipe);
            editing = undefined;
            recipes = await attrs.client.listRecipes();
          });
        },
        problem !== undefined,
      ),
      button(t('button', 'cancel'), () => {
        editing = undefined;
      }),
    ];
  }

  function runner(attrs: RecipesDialogAttrs, recipe: Recipe): m.Children {
    const runnable =
      preview?.runnable === true && run === undefined && (attrs.request?.selection.length ?? 0) > 0;
    return [
      m('h6', recipe.name),
      promptNames(recipe).map((name) =>
        input(name, folders[name] ?? attrs.request?.opposite?.uri ?? '', (value) => {
          folders = { ...folders, [name]: value };
        }),
      ),
      preview?.steps.map((step, index) =>
        m('.fm-recipe-preview', { key: index }, [
          m(
            'strong',
            `${index + 1}. ${t('recipes', `step_${recipe.steps[index]?.type ?? 'trash'}`)}`,
          ),
          step.requiresConfirmation
            ? m('p.fm-geo-warning', t('recipes', 'willTrash', step.items.length))
            : undefined,
          m(
            'ul',
            step.items
              .slice(0, 20)
              .map((item) =>
                m(
                  'li',
                  item.to == null
                    ? item.from
                    : `${item.from} → ${decodeURIComponent(item.to.uri.replace(/^file:\/\//, ''))}`,
                ),
              ),
          ),
          step.problems.map((found) =>
            m(
              'p.fm-field-error',
              t('recipes', `problem_${found.code}` as 'problem_notWritable', {
                subject: found.subject ?? '',
              }),
            ),
          ),
        ]),
      ),
      run === undefined
        ? undefined
        : m(
            'p',
            { role: 'status' },
            t('recipes', `run_${run.state}`, { step: run.step + 1, steps: run.steps }),
          ),
      run?.problem == null
        ? undefined
        : m(
            'p.fm-field-error',
            t('recipes', `problem_${run.problem.code}` as 'problem_notWritable', {
              subject: run.problem.subject ?? '',
            }),
          ),
      button(t('recipes', 'check'), () => {
        run = undefined;
        void check(attrs, recipe);
      }),
      button(t('recipes', 'run'), () => void start(attrs, recipe), !runnable),
      run?.state === 'running'
        ? button(t('button', 'cancel'), () => {
            const id = run?.id;
            if (id !== undefined) void attempt(() => attrs.client.cancelRecipeRun(id));
          })
        : undefined,
      button(t('recipes', 'back'), reset),
    ];
  }

  function list(attrs: RecipesDialogAttrs): m.Children {
    return [
      recipes.length === 0 ? m('p.fm-geo-hint', t('recipes', 'none')) : undefined,
      recipes.map((recipe) =>
        m('.fm-recipe-row', { key: recipe.id }, [
          m('strong', recipe.name),
          button(
            t('recipes', 'run'),
            () => void check(attrs, recipe),
            (attrs.request?.selection.length ?? 0) === 0,
          ),
          button(t('recipes', 'edit'), () => {
            editing = structuredClone(recipe);
          }),
          button(t('recipes', 'duplicate'), () => {
            void attempt(async () => {
              const name = t('recipes', 'copyName', { name: recipe.name });
              await attrs.client.saveRecipe(duplicateOf(recipe, crypto.randomUUID(), name));
              recipes = await attrs.client.listRecipes();
            });
          }),
          button(t('recipes', 'export'), () => attrs.onCopy(exportRecipes([recipe]))),
          button(t('recipes', 'delete'), () => {
            void attempt(async () => {
              await attrs.client.deleteRecipe(recipe.id);
              recipes = await attrs.client.listRecipes();
            });
          }),
        ]),
      ),
      button(t('recipes', 'new'), () => {
        editing = newRecipe(crypto.randomUUID(), '');
      }),
      button(t('recipes', 'import'), () => {
        importText = '';
      }),
      importText === undefined
        ? undefined
        : [
            m('textarea.browser-default', {
              rows: 6,
              'aria-label': t('recipes', 'importHint'),
              placeholder: t('recipes', 'importHint'),
              value: importText,
              oninput: (event: Event) => {
                importText = (event.currentTarget as HTMLTextAreaElement).value;
              },
            }),
            button(
              t('recipes', 'import'),
              () => {
                const text = importText ?? '';
                void attempt(async () => {
                  await attrs.client.importRecipes(text);
                  importText = undefined;
                  recipes = await attrs.client.listRecipes();
                });
              },
              importText.trim() === '',
            ),
          ],
    ];
  }

  return {
    onremove: reset,
    view: ({ attrs }) => {
      if (attrs.request !== shown) {
        shown = attrs.request;
        reset();
        folders = {};
        if (attrs.request !== undefined) void reload(attrs.client);
      }
      return m(LazyModalPanel, {
        title: t('recipes', 'title'),
        className: 'fm-dense-modal',
        description:
          attrs.request === undefined
            ? undefined
            : m('.fm-recipes', [
                failure === undefined
                  ? undefined
                  : m('p.fm-field-error', { role: 'alert' }, failure),
                editing !== undefined
                  ? editor(attrs, editing)
                  : checking !== undefined
                    ? runner(attrs, checking)
                    : list(attrs),
              ]),
        isOpen: attrs.request !== undefined,
        closeOnEsc: true,
        onToggle: (open: boolean) => {
          if (!open) attrs.onClose();
        },
        buttons: [{ label: t('button', 'close'), onclick: attrs.onClose }],
      });
    },
  };
};
