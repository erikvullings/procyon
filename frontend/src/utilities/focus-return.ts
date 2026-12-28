/**
 * Focus return for surfaces that are not a `ModalPanel` (which does its own): remember what had
 * focus when one opens, and give it back when it closes (task 0530).
 */
export function captureFocus(): () => void {
  const invoker = document.activeElement;
  return () => {
    if (invoker instanceof HTMLElement && invoker !== document.body && invoker.isConnected) {
      invoker.focus();
    }
  };
}
