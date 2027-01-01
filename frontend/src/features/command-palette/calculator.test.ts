import { describe, expect, it, vi } from 'vitest';

import { createCalculator } from './calculator';

describe('palette calculator', () => {
  it('shows the value of the latest expression only', async () => {
    const answers = new Map<string, (value: string) => void>();
    const calculate = vi.fn(
      (expression: string) =>
        new Promise<string>((resolve) => {
          answers.set(expression, resolve);
        }),
    );
    const redraw = vi.fn();
    const calculator = createCalculator(redraw);

    expect(calculator.of('=', calculate)).toEqual({ kind: 'empty' });
    expect(calculator.of('= 2+2', calculate)).toEqual({ kind: 'working' });
    calculator.of('= 2+2', calculate);
    calculator.of('=2+3', calculate);
    expect(calculate).toHaveBeenCalledTimes(2);

    answers.get('2+3')?.('5');
    answers.get('2+2')?.('4');
    await Promise.resolve();

    expect(calculator.of('=2+3', calculate)).toEqual({ kind: 'value', value: '5' });
    expect(redraw).toHaveBeenCalledOnce();
  });

  it('says what is wrong with an expression', async () => {
    const calculator = createCalculator(() => {});
    const calculate = () => Promise.reject(new Error('units differ'));

    calculator.of('=1 kg to m', calculate);
    await Promise.resolve();
    await Promise.resolve();

    expect(calculator.of('=1 kg to m', calculate)).toEqual({
      kind: 'error',
      message: 'units differ',
    });
  });
});
