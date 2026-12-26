import { useEffect, useState } from 'react';

import { send, message, useData } from './api';
import type { Project, Task } from './api';
import { Dialog, LoadError, onSubmit } from './parts';
import type { PageProps } from './parts';

const PAGE = 20;
const FREE_LIMIT = 3;

function Editor({ project, onClose, onSaved }: { project: Project | undefined; onClose: () => void; onSaved: (text: string) => void }) {
  const [name, setName] = useState(project?.name ?? '');
  const [budget, setBudget] = useState(String(project?.budget ?? 0));
  const [error, setError] = useState('');
  const save = async (): Promise<void> => {
    if (name.trim() === '') {
      setError('Enter a project name');
      return;
    }
    if (!/^\d+$/u.test(budget)) {
      setError('Budget must be a whole number');
      return;
    }
    const body = { name: name.trim(), budget: Number(budget) };
    try {
      await (project === undefined ? send('POST', 'projects', { ...body, status: 'active' }) : send('PATCH', `projects/${project.id}`, body));
      onSaved(project === undefined ? 'Project created' : 'Project saved');
    } catch (error_) {
      setError(message(error_));
    }
  };
  return (
    <Dialog title={project === undefined ? 'New project' : 'Edit project'} onClose={onClose}>
      <form className="box" style={{ padding: 0 }} onSubmit={onSubmit(save)}>
        <label className="stack">Name<input value={name} onChange={(e) => { setName(e.target.value); }} /></label>
        <label className="stack">Budget<input value={budget} inputMode="numeric" onChange={(e) => { setBudget(e.target.value); }} /></label>
        {error === '' ? undefined : <p className="error" role="alert">{error}</p>}
        <div>
          <button className="main" type="submit">Save</button>{' '}
          <button type="button" onClick={onClose}>Cancel</button>
        </div>
      </form>
    </Dialog>
  );
}

export function Projects({ me, say, go }: PageProps) {
  const { data, error, reload } = useData<Array<Project>>('projects');
  const [typed, setTyped] = useState('');
  const [search, setSearch] = useState('');
  const [status, setStatus] = useState('all');
  const [page, setPage] = useState(0);
  const [editing, setEditing] = useState<Project | 'new'>();
  const [removing, setRemoving] = useState<Project>();
  useEffect(() => {
    const timer = setTimeout(() => {
      setSearch(typed);
      setPage(0);
    }, 250);
    return () => {
      clearTimeout(timer);
    };
  }, [typed]);

  if (error !== '') {
    return <LoadError error={error} retry={reload} />;
  }
  if (data === undefined) {
    return <p role="status">Loading projects…</p>;
  }
  const canEdit = me.role !== 'viewer';
  const canDelete = me.role === 'owner' || me.role === 'admin';
  const full = me.plan === 'free' && data.length >= FREE_LIMIT;
  const found = data.filter((p) => p.name.toLowerCase().includes(search.toLowerCase()) && (status === 'all' || p.status === status));
  const shown = found.slice(page * PAGE, (page + 1) * PAGE);
  const saved = async (text: string): Promise<void> => {
    setEditing(undefined);
    await reload();
    say(text);
  };
  const remove = async (project: Project): Promise<void> => {
    try {
      await send('DELETE', `projects/${project.id}`);
      await reload();
      say('Project deleted');
    } catch (error_) {
      say(message(error_));
    }
    setRemoving(undefined);
  };
  return (
    <>
      <div className="bar">
        <h1>Projects</h1>
        {canEdit ? <button className="main" type="button" disabled={full} onClick={() => { setEditing('new'); }}>New project</button> : undefined}
      </div>
      {full && canEdit ? <p role="status">The free plan includes {FREE_LIMIT} projects. Upgrade to add more.</p> : undefined}
      {data.length === 0 ? (
        <div className="note">
          <h2>No projects yet</h2>
          <p>{canEdit ? 'Create one to start tracking work.' : 'Projects your team creates will show up here.'}</p>
        </div>
      ) : (
        <>
          <div className="bar">
            <input type="search" aria-label="Search projects" placeholder="Search" value={typed} onChange={(e) => { setTyped(e.target.value); }} />
            <select aria-label="Status" value={status} onChange={(e) => { setStatus(e.target.value); setPage(0); }}>
              <option value="all">All</option><option value="active">Active</option><option value="paused">Paused</option><option value="done">Done</option>
            </select>
            <span role="status">{found.length} {found.length === 1 ? 'project' : 'projects'}</span>
          </div>
          {found.length === 0 ? <div className="note"><h2>No matching projects</h2></div> : (
            <div className="scroll">
              <table>
                <thead><tr><th>Name</th><th>Status</th><th>Budget</th>{canEdit ? <th>Actions</th> : undefined}</tr></thead>
                <tbody>
                  {shown.map((project) => (
                    <tr key={project.id}>
                      <td><a href={`/projects/${project.id}`} onClick={(e) => { e.preventDefault(); go(`/projects/${project.id}`); }}>{project.name}</a></td>
                      <td>{project.status}</td>
                      <td>${project.budget.toLocaleString('en-US')}</td>
                      {canEdit ? (
                        <td className="acts">
                          <button type="button" onClick={() => { setEditing(project); }}>Edit</button>
                          {canDelete ? <button className="bad" type="button" onClick={() => { setRemoving(project); }}>Delete</button> : undefined}
                        </td>
                      ) : undefined}
                    </tr>
                  ))}
                </tbody>
              </table>
            </div>
          )}
          {found.length > PAGE ? (
            <div className="bar" style={{ marginTop: 14 }}>
              <button type="button" disabled={page === 0} onClick={() => { setPage(page - 1); }}>Previous</button>
              <span>Page {page + 1} of {Math.ceil(found.length / PAGE)}</span>
              <button type="button" disabled={(page + 1) * PAGE >= found.length} onClick={() => { setPage(page + 1); }}>Next</button>
            </div>
          ) : undefined}
        </>
      )}
      {editing === undefined ? undefined : (
        <Editor project={editing === 'new' ? undefined : editing} onClose={() => { setEditing(undefined); }} onSaved={(text) => { void saved(text); }} />
      )}
      {removing === undefined ? undefined : (
        <Dialog title="Delete project?" onClose={() => { setRemoving(undefined); }}>
          <p>“{removing.name}” will be deleted for everyone.</p>
          <div>
            <button className="bad" type="button" onClick={() => { void remove(removing); }}>Delete project</button>{' '}
            <button type="button" onClick={() => { setRemoving(undefined); }}>Cancel</button>
          </div>
        </Dialog>
      )}
    </>
  );
}

export function ProjectPage({ me, id, go }: PageProps & { id: string }) {
  const project = useData<Project>(`projects/${id}`);
  const tasks = useData<Array<Task>>('tasks');
  const [title, setTitle] = useState('');
  const [error, setError] = useState('');
  const canEdit = me.role !== 'viewer';
  if (project.error !== '') {
    return (
      <div className="note">
        <h1>Project not found</h1>
        <p>It may have been deleted.</p>
        <button type="button" onClick={() => { go('/projects'); }}>Back to projects</button>
      </div>
    );
  }
  if (project.data === undefined || tasks.data === undefined) {
    return <p role="status">Loading project…</p>;
  }
  const mine = tasks.data.filter((task) => task.project_id === Number(id));
  const change = async (work: Promise<void>): Promise<void> => {
    try {
      await work;
      setError('');
      await tasks.reload();
    } catch (error_) {
      setError(message(error_));
    }
  };
  const add = async (): Promise<void> => {
    if (title.trim() !== '') {
      await change(send('POST', 'tasks', { project_id: Number(id), title: title.trim(), done: 0 }));
      setTitle('');
    }
  };
  return (
    <>
      <div className="bar"><h1>{project.data.name}</h1><span role="status">{mine.filter((t) => t.done === 1).length} of {mine.length} done</span></div>
      {error === '' ? undefined : <p className="error" role="alert">{error}</p>}
      {mine.length === 0 ? <div className="note" style={{ marginBottom: 16 }}><h2>No tasks yet</h2></div> : (
        <ul className="tasks">
          {mine.map((task) => (
            <li key={task.id}>
              <label>
                <input type="checkbox" checked={task.done === 1} disabled={!canEdit} onChange={() => { void change(send('PATCH', `tasks/${task.id}`, { done: 1 - task.done })); }} />
                {task.title}
              </label>
            </li>
          ))}
        </ul>
      )}
      {canEdit ? (
        <form className="bar" onSubmit={onSubmit(add)}>
          <input aria-label="New task" placeholder="Add a task" value={title} onChange={(e) => { setTitle(e.target.value); }} />
          <button type="submit">Add task</button>
        </form>
      ) : undefined}
    </>
  );
}
