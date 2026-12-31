// `zustand` as seen by the tests (installed by `vi.mock("zustand", ...)` in src/test/setup.ts). It follows the
// Zustand docs ("Testing" guide): every store created through it remembers its initial state, and
// `resetAllStores()` puts all of them back after each test. Stores need no test-only code of their own.
import { act } from "@testing-library/react";
import { vi } from "vitest";
import type * as Zustand from "zustand";

const resetFns = new Set<() => void>();

/** Puts every Zustand store back in its initial state (src/test/setup.ts calls it after each test). */
export function resetAllStores(): void {
  act(() => {
    for (const reset of resetFns) reset();
  });
}

function track<S>(store: Zustand.StoreApi<S>): void {
  const initial = store.getInitialState();
  resetFns.add(() => store.setState(initial, true));
}

/** The real `zustand` module with `create`/`createStore` wrapped to register each store for the reset. */
export async function zustandWithReset(): Promise<typeof Zustand> {
  const actual = await vi.importActual<typeof Zustand>("zustand");

  const createTracked = <T>(creator: Zustand.StateCreator<T>) => {
    const store = actual.create(creator);
    track(store);
    return store;
  };
  const createStoreTracked = <T>(creator: Zustand.StateCreator<T>) => {
    const store = actual.createStore(creator);
    track(store);
    return store;
  };

  return {
    ...actual,
    create: (<T>(creator?: Zustand.StateCreator<T>) =>
      creator ? createTracked(creator) : createTracked) as typeof Zustand.create,
    createStore: (<T>(creator?: Zustand.StateCreator<T>) =>
      creator ? createStoreTracked(creator) : createStoreTracked) as typeof Zustand.createStore,
  };
}
