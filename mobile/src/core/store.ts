import { useSyncExternalStore } from 'react';

export class Store<T> {
  private state: T;
  private listeners = new Set<() => void>();

  constructor(initial: T) {
    this.state = initial;
  }

  getSnapshot = (): T => this.state;

  setState = (next: T | ((prev: T) => T)): void => {
    const value =
      typeof next === 'function'
        ? (next as (prev: T) => T)(this.state)
        : next;
    if (Object.is(value, this.state)) return;
    this.state = value;
    for (const listener of [...this.listeners]) listener();
  };

  update = (transform: (prev: T) => T): void => {
    this.setState(transform);
  };

  subscribe = (listener: () => void): (() => void) => {
    this.listeners.add(listener);
    return () => {
      this.listeners.delete(listener);
    };
  };
}

export function useStore<T>(store: Store<T>): T {
  return useSyncExternalStore(store.subscribe, store.getSnapshot, store.getSnapshot);
}
