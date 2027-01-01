/** The `=` calculator of the command palette (task 0570): the value follows what is typed. */
import { t } from '../../i18n';

export const CALCULATOR_PREFIX = '=';

export type Calculate = (expression: string) => Promise<string>;

export type Calculation =
  | { readonly kind: 'empty' }
  | { readonly kind: 'working' }
  | { readonly kind: 'value'; readonly value: string }
  | { readonly kind: 'error'; readonly message: string };

/**
 * `of` answers from the last evaluation and starts one for a new expression; `redraw` says its
 * answer arrived. Only the answer for the latest expression is ever shown.
 */
export function createCalculator(redraw: () => void) {
  let expression: string | undefined;
  let calculation: Calculation = { kind: 'empty' };

  return {
    /** Forgets the last answer, so that a failed request is tried again. */
    reset(): void {
      expression = undefined;
      calculation = { kind: 'empty' };
    },
    of(query: string, calculate: Calculate): Calculation {
      const next = query.slice(CALCULATOR_PREFIX.length).trim();
      if (next === expression) return calculation;
      expression = next;
      if (next === '') {
        calculation = { kind: 'empty' };
        return calculation;
      }
      calculation = { kind: 'working' };
      const land = (landed: Calculation): void => {
        if (expression !== next) return;
        calculation = landed;
        redraw();
      };
      void calculate(next).then(
        (value) => land({ kind: 'value', value }),
        (error: unknown) =>
          land({
            kind: 'error',
            message: error instanceof Error ? error.message : t('calculator', 'failed'),
          }),
      );
      return calculation;
    },
  };
}
