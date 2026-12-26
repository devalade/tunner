import { useCallback, useEffect, useRef, useState } from 'react';
import { createRoot } from 'react-dom/client';

import { useData } from './api';
import type { Me } from './api';
import { Assistant, Members, Settings } from './pages';
import type { PageProps } from './parts';
import { ProjectPage, Projects } from './projects';

const LINKS = [['/projects', 'Projects'], ['/members', 'Members'], ['/assistant', 'Assistant'], ['/settings', 'Settings']] as const;

function Page({ path, ...props }: PageProps & { path: string }) {
  const id = /^\/projects\/(?<id>\d+)$/u.exec(path)?.groups?.id;
  if (id !== undefined) {
    return <ProjectPage key={id} id={id} {...props} />;
  }
  switch (path) {
    case '/':
    case '/projects': {
      return <Projects {...props} />;
    }
    case '/members': {
      return <Members {...props} />;
    }
    case '/assistant': {
      return <Assistant {...props} />;
    }
    case '/settings': {
      return <Settings {...props} />;
    }
    default: {
      return <h1>Page not found</h1>;
    }
  }
}

function App() {
  const { data: me } = useData<Me>('me');
  const [path, setPath] = useState(location.pathname);
  const [toast, setToast] = useState('');
  const timer = useRef<ReturnType<typeof setTimeout>>(undefined);
  useEffect(() => {
    const sync = (): void => {
      setPath(location.pathname);
    };
    addEventListener('popstate', sync);
    return () => {
      removeEventListener('popstate', sync);
    };
  }, []);
  const go = useCallback((to: string) => {
    history.pushState(undefined, '', to);
    setPath(to);
  }, []);
  const say = useCallback((text: string) => {
    clearTimeout(timer.current);
    setToast(text);
    timer.current = setTimeout(() => {
      setToast('');
    }, 4000);
  }, []);
  if (me === undefined) {
    return <p role="status">Loading…</p>;
  }
  return (
    <div className="shell">
      <nav className="side" aria-label="Main">
        <strong>Workbench</strong>
        {LINKS.map(([to, label]) => (
          <a key={to} href={to} aria-current={path.startsWith(to) ? 'page' : undefined} onClick={(e) => { e.preventDefault(); go(to); }}>{label}</a>
        ))}
        <span className="who">{me.role}, {me.plan} plan</span>
      </nav>
      <main><Page path={path} me={me} say={say} go={go} /></main>
      {toast === '' ? undefined : <div className="toast" role="status">{toast}</div>}
    </div>
  );
}

const root = document.querySelector('#root');
if (root !== null) {
  createRoot(root).render(<App />);
}
