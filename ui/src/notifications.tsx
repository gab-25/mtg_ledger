import { createContext, useCallback, useContext, useEffect, useRef, useState, type ReactNode } from "react";
import type { Msg } from "./api/types";
import { useNavigationCount } from "./router/location";
import { Alert } from "@/components/ui/alert";

export type { Msg };

/** Like django.contrib.messages: shown on this page, or after a redirect when afterNavigation is set. */
type Entry = Msg & { id: number; navigations: number };
type Notify = (msgs: Msg[], opts?: { afterNavigation?: boolean }) => void;

const NotifyContext = createContext<Notify>(() => {});
const EntriesContext = createContext<Entry[]>([]);

let nextId = 1;

export function NotificationsProvider({ children }: { children: ReactNode }) {
  const [entries, setEntries] = useState<Entry[]>([]);
  // Every navigation counts, also one to the URL already shown (as a Django redirect to the same page).
  const navigation = useNavigationCount();
  const first = useRef(true);

  // Each navigation uses up one "navigation" of every message; a message with none left goes away.
  useEffect(() => {
    if (first.current) {
      first.current = false;
      return;
    }
    setEntries((list) => list.filter((m) => m.navigations > 0).map((m) => ({ ...m, navigations: m.navigations - 1 })));
  }, [navigation]);

  const notify = useCallback<Notify>((msgs, opts) => {
    const navigations = opts?.afterNavigation ? 1 : 0;
    // A new action is a new request: the messages already shown are consumed, as with Django.
    setEntries(msgs.map((m) => ({ ...m, id: nextId++, navigations })));
  }, []);

  return (
    <NotifyContext.Provider value={notify}>
      <EntriesContext.Provider value={entries}>{children}</EntriesContext.Provider>
    </NotifyContext.Provider>
  );
}

export const useNotify = () => useContext(NotifyContext);

/** The message list of base.html. */
export function Messages() {
  const entries = useContext(EntriesContext);
  if (!entries.length) return null;
  return (
    <ul className="m-0 flex list-none flex-col gap-2 p-0 print:hidden" role="status">
      {entries.map((m) => (
        <li key={m.id}>
          <Alert variant={m.level} role={undefined}>
            {m.text}
          </Alert>
        </li>
      ))}
    </ul>
  );
}
