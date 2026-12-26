import { useEffect, useState } from 'react';

export interface Me { role: 'owner' | 'admin' | 'member' | 'viewer'; plan: 'free' | 'team' | 'enterprise' }
export interface Project { id: number; name: string; status: 'active' | 'paused' | 'done'; budget: number }
export interface Task { id: number; project_id: number; title: string; done: 0 | 1 }
export interface Member { id: number; name: string; email: string; role: string }
export interface Workspace { id: number; name: string }

/** The API's schema is the contract, so a body that arrived is taken as the type asked for. */
function isBody<T>(data: unknown): data is T {
  return data !== undefined && data !== null;
}

const isProblem = (data: unknown): data is { error: string } => typeof data === 'object' && data !== null && 'error' in data;

async function request(method: string, path: string, body?: object): Promise<Response> {
  const response = await fetch(`/api/${path}`, {
    method,
    headers: { 'content-type': 'application/json' },
    body: body === undefined ? null : JSON.stringify(body),
  });
  if (!response.ok) {
    const problem: unknown = await response.json();
    throw new Error(isProblem(problem) ? problem.error : 'Something went wrong');
  }
  return response;
}

export async function send(method: 'POST' | 'PATCH' | 'DELETE', path: string, body?: object): Promise<void> {
  await request(method, path, body);
}

export function message(error: unknown): string {
  return error instanceof Error ? error.message : String(error);
}

interface Loaded<T> { data?: T; error: string }

async function load<T>(path: string): Promise<Loaded<T>> {
  try {
    const response = await request('GET', path);
    const data: unknown = await response.json();
    return isBody<T>(data) ? { data, error: '' } : { error: 'The server sent nothing back' };
  } catch (error) {
    return { error: message(error) };
  }
}

export function useData<T>(path: string): { data: T | undefined; error: string; reload: () => Promise<void> } {
  const [{ data, error }, setLoaded] = useState<Loaded<T>>({ error: '' });
  useEffect(() => {
    let current = true;
    void load<T>(path).then((next) => {
      if (current) {
        setLoaded(next);
      }
    });
    return () => {
      current = false;
    };
  }, [path]);
  const reload = async (): Promise<void> => {
    setLoaded(await load<T>(path));
  };
  return { data, error, reload };
}
