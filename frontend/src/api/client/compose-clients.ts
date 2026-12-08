/**
 * Composition of capability sub-clients into one composite client (`FileManagerClient`).
 *
 * The composite's *type* is declared once (an interface merged into the class, see
 * `MockFileManagerClient`), so callers keep full type safety; `delegateMethods` supplies the
 * matching *runtime* forwarders, so the composite needs no hand-written pass-through per method.
 */

type AnyFunction = (...args: never[]) => unknown;
type Forwarder = (...args: unknown[]) => unknown;

/** A class whose instances are sub-clients: only its prototype is read. */
interface ClientClass {
  readonly prototype: object;
}

/** The names and implementations of the methods a prototype chain defines. */
function methodsOf(prototype: object): Map<string, AnyFunction> {
  const methods = new Map<string, AnyFunction>();
  for (
    let proto: object | null = prototype;
    proto !== null && proto !== Object.prototype;
    proto = Object.getPrototypeOf(proto)
  ) {
    for (const name of Object.getOwnPropertyNames(proto)) {
      if (name === 'constructor' || methods.has(name)) continue;
      const descriptor = Object.getOwnPropertyDescriptor(proto, name);
      if (typeof descriptor?.value === 'function') methods.set(name, descriptor.value);
    }
  }
  return methods;
}

/**
 * Installs, on `composite.prototype`, one forwarding method per method of each part class: the
 * method calls the same-named method on the instance property named by the part's key (`this[key]`).
 * Members the composite already defines win; two parts providing the same name throws at load time.
 *
 * The forwarders live on the prototype (not per instance), so `vi.spyOn(Composite.prototype, ...)`
 * and per-instance spies behave as they did with hand-written pass-throughs.
 */
export function delegateMethods(
  composite: ClientClass,
  parts: Readonly<Record<string, ClientClass>>,
): void {
  const owners = new Map<string, string>();
  for (const [key, part] of Object.entries(parts)) {
    for (const name of methodsOf(part.prototype).keys()) {
      const earlier = owners.get(name);
      if (earlier !== undefined) {
        throw new Error(
          `Cannot compose clients: '${name}' is provided by '${earlier}' and '${key}'`,
        );
      }
      if (Object.hasOwn(composite.prototype, name)) continue;
      owners.set(name, key);
      Object.defineProperty(composite.prototype, name, {
        value(this: Record<string, Record<string, Forwarder> | undefined>, ...args: unknown[]) {
          const target = this[key];
          if (target === undefined) throw new Error(`Composite is missing part '${key}'`);
          return target[name]?.(...args);
        },
        writable: true,
        configurable: true,
        enumerable: false,
      });
    }
  }
}
