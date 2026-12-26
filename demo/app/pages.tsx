import { useState } from 'react';

import { send, message, useData } from './api';
import type { Member, Workspace } from './api';
import { LoadError, onSubmit } from './parts';
import type { PageProps } from './parts';

export function Members({ me, say }: PageProps) {
  const { data, error, reload } = useData<Array<Member>>('members');
  const [email, setEmail] = useState('');
  const [problem, setProblem] = useState('');
  if (error !== '') {
    return <LoadError error={error} retry={reload} />;
  }
  if (data === undefined) {
    return <p role="status">Loading members…</p>;
  }
  const manage = me.role === 'owner' || me.role === 'admin';
  const change = async (work: () => Promise<void>, text: string): Promise<void> => {
    try {
      await work();
      setProblem('');
      setEmail('');
      await reload();
      say(text);
    } catch (error_) {
      setProblem(message(error_));
    }
  };
  const invite = async (): Promise<void> => {
    if (!/^\S+@\S+\.\S+$/u.test(email)) {
      setProblem('Enter a valid email address');
      return;
    }
    if (data.some((member) => member.email === email.toLowerCase())) {
      setProblem('That person is already a member');
      return;
    }
    await change(() => send('POST', 'members', { name: email.split('@')[0], email: email.toLowerCase(), role: 'member' }), 'Invitation sent');
  };
  return (
    <>
      <div className="bar"><h1>Members</h1><span role="status">{data.length} {data.length === 1 ? 'person' : 'people'}</span></div>
      {manage ? (
        <form className="bar" onSubmit={onSubmit(invite)}>
          <input aria-label="Email" placeholder="name@company.com" value={email} onChange={(e) => { setEmail(e.target.value); }} />
          <button className="main" type="submit">Invite</button>
          {problem === '' ? undefined : <p className="error" role="alert">{problem}</p>}
        </form>
      ) : <p>Ask an admin to invite people.</p>}
      <div className="scroll">
        <table>
          <thead><tr><th>Name</th>{manage ? <th>Email</th> : undefined}<th>Role</th></tr></thead>
          <tbody>
            {data.map((member) => (
              <tr key={member.id}>
                <td>{member.name}</td>
                {manage ? <td>{member.email}</td> : undefined}
                <td>
                  {manage && member.role !== 'owner' ? (
                    <select aria-label={`Role for ${member.name}`} value={member.role} onChange={(e) => { const role = e.target.value; void change(() => send('PATCH', `members/${member.id}`, { role }), 'Role updated'); }}>
                      <option value="admin">Admin</option><option value="member">Member</option><option value="viewer">Viewer</option>
                    </select>
                  ) : member.role}
                </td>
              </tr>
            ))}
          </tbody>
        </table>
      </div>
    </>
  );
}

const isDelta = (event: unknown): event is { delta: string } => typeof event === 'object' && event !== null && 'delta' in event;

interface Turn { id: number; from: 'me' | 'ai'; text: string }

export function Assistant({ me }: PageProps) {
  const [turns, setTurns] = useState<Array<Turn>>([]);
  const [draft, setDraft] = useState('');
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState('');
  if (me.plan === 'free') {
    return <div className="note"><h1>Assistant</h1><p>The assistant is included in the Team plan.</p>{me.role === 'owner' ? <button type="button">Upgrade</button> : <p>Ask the workspace owner to upgrade.</p>}</div>;
  }
  const ask = async (): Promise<void> => {
    const text = draft.trim();
    if (text === '' || busy) {
      return;
    }
    const id = turns.length;
    setTurns((all) => [...all, { id, from: 'me', text }]);
    setDraft('');
    setError('');
    setBusy(true);
    try {
      const response = await fetch('/api/chat', { method: 'POST', body: JSON.stringify({ message: text }) });
      if (!response.ok || response.body === null) {
        throw new Error('The assistant is unavailable. Try again.');
      }
      const reader = response.body.pipeThrough(new TextDecoderStream()).getReader();
      let buffer = '';
      let answer = '';
      setTurns((all) => [...all, { id: id + 1, from: 'ai', text: '' }]);
      for (;;) {
        const { done, value } = await reader.read();
        if (done) {
          break;
        }
        buffer += value;
        const events = buffer.split('\n\n');
        buffer = events.pop() ?? '';
        for (const line of events) {
          const data = line.replace('data: ', '');
          if (data !== '[DONE]') {
            const event: unknown = JSON.parse(data);
            if (isDelta(event)) {
              const { delta } = event;
              answer += delta;
            }
          }
        }
        const soFar = answer;
        setTurns((all) => all.map((turn) => (turn.id === id + 1 ? { ...turn, text: soFar } : turn)));
      }
    } catch (error_) {
      setError(message(error_));
    } finally {
      setBusy(false);
    }
  };
  return (
    <>
      <div className="bar"><h1>Assistant</h1></div>
      {turns.length === 0 ? <p>Ask about your projects, budgets or people.</p> : (
        <div className="chat" role="log">
          {turns.map((turn) => <article key={turn.id} className={turn.from} aria-label={turn.from === 'me' ? 'You' : 'Assistant'}>{turn.text}</article>)}
        </div>
      )}
      {error === '' ? undefined : <p className="error" role="alert">{error}</p>}
      <form className="bar" onSubmit={onSubmit(ask)}>
        <input aria-label="Message" value={draft} onChange={(e) => { setDraft(e.target.value); }} />
        <button className="main" type="submit" disabled={busy}>Send</button>
      </form>
    </>
  );
}

export function Settings({ me, say }: PageProps) {
  const { data, error, reload } = useData<Array<Workspace>>('workspace');
  const [name, setName] = useState<string>();
  const [problem, setProblem] = useState('');
  const workspace = data?.[0];
  if (error !== '') {
    return <LoadError error={error} retry={reload} />;
  }
  if (workspace === undefined) {
    return <p role="status">Loading settings…</p>;
  }
  const canEdit = me.role === 'owner' || me.role === 'admin';
  const value = name ?? workspace.name;
  const save = async (): Promise<void> => {
    if (value.trim() === '') {
      setProblem('Enter a workspace name');
      return;
    }
    try {
      await send('PATCH', `workspace/${workspace.id}`, { name: value.trim() });
      setProblem('');
      setName(undefined);
      await reload();
      say('Settings saved');
    } catch (error_) {
      setProblem(message(error_));
    }
  };
  return (
    <>
      <div className="bar"><h1>Settings</h1></div>
      <form className="form" onSubmit={onSubmit(save)}>
        <label className="stack">Workspace name<input value={value} disabled={!canEdit} onChange={(e) => { setName(e.target.value); }} /></label>
        {problem === '' ? undefined : <p className="error" role="alert">{problem}</p>}
        {canEdit ? <button className="main" type="submit" disabled={value === workspace.name}>Save changes</button> : <p>Only admins can change these settings.</p>}
      </form>
      <h2>Plan</h2>
      <p>You’re on the {me.plan} plan.</p>
      {me.role === 'owner' && me.plan !== 'enterprise' ? <button type="button">Change plan</button> : undefined}
    </>
  );
}
