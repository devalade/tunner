import { useEffect } from 'react';
import type { FormEvent, ReactNode } from 'react';

import type { Me } from './api';

export interface PageProps { me: Me; say: (text: string) => void; go: (path: string) => void }

export function Dialog({ title, onClose, children }: { title: string; onClose: () => void; children: ReactNode }) {
  useEffect(() => {
    const close = (event: KeyboardEvent): void => {
      if (event.key === 'Escape') {
        onClose();
      }
    };
    addEventListener('keydown', close);
    return () => {
      removeEventListener('keydown', close);
    };
  }, [onClose]);
  return (
    <div className="veil">
      <div className="box" role="dialog" aria-modal="true" aria-label={title}>
        <h2>{title}</h2>
        {children}
      </div>
    </div>
  );
}

export function LoadError({ error, retry }: { error: string; retry: () => Promise<void> }) {
  return (
    <div className="note" role="alert">
      <h2>We couldn’t load this</h2>
      <p>{error}</p>
      <button type="button" onClick={() => { void retry(); }}>Try again</button>
    </div>
  );
}

export function onSubmit(action: () => Promise<void>) {
  return (event: FormEvent): void => {
    event.preventDefault();
    void action();
  };
}
