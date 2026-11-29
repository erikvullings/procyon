/**
 * Test helpers for the shared tick box (`tick-box.ts`). The box is a `role="checkbox"`
 * element whose state lives in `aria-checked`, and a click toggles it.
 */

/** Whether a tick box element is ticked. Accepts the tick box or a row containing it. */
export function isTicked(element: Element | null | undefined): boolean {
  const box =
    element?.matches('[role="checkbox"]') === true
      ? element
      : element?.querySelector('[role="checkbox"]');
  return box?.getAttribute('aria-checked') === 'true';
}

/** Clicks the tick box until it reads `value`, the way a user would. */
export function setTicked(element: Element | null | undefined, value: boolean): void {
  const box =
    element?.matches('[role="checkbox"]') === true
      ? element
      : element?.querySelector<HTMLElement>('[role="checkbox"]');
  if (box === null || box === undefined) throw new Error('tick box missing');
  if (isTicked(box) !== value) (box as HTMLElement).click();
}
