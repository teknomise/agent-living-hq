import { useEffect, useRef, useState } from 'react';
import { notificationPermission, type NotifySettings } from '../components/NotificationSettings';
import type { ServerAttentionItem } from './api';
import { NOTIFIED_KEY } from './forgetAccount';
import { AttentionNotifier } from './notify';

const SETTINGS_KEY = 'ahq.notify.v1';

function read<T>(key: string, fallback: T): T {
  try {
    const raw = window.localStorage.getItem(key);
    return raw ? (JSON.parse(raw) as T) : fallback;
  } catch {
    return fallback;
  }
}

function write(key: string, value: unknown): void {
  try {
    window.localStorage.setItem(key, JSON.stringify(value));
  } catch {
    /* storage unavailable: settings and history are not kept */
  }
}

/** A short tone. Silent when the browser does not let the page make a sound yet. */
function beep(): void {
  try {
    const audio = new AudioContext();
    const tone = audio.createOscillator();
    const volume = audio.createGain();
    volume.gain.value = 0.08;
    tone.frequency.value = 880;
    tone.connect(volume).connect(audio.destination);
    tone.start();
    tone.stop(audio.currentTime + 0.18);
    tone.onended = () => void audio.close();
  } catch {
    /* no sound */
  }
}

export function useAttentionNotifications(
  items: ServerAttentionItem[],
  ready: boolean,
  workspaceName: (item: ServerAttentionItem) => string,
  open: (item: ServerAttentionItem) => void,
) {
  const [settings, setSettings] = useState<NotifySettings>(() =>
    read(SETTINGS_KEY, { enabled: false, muted: false }),
  );
  const onOpen = useRef(open);
  onOpen.current = open;
  const names = useRef(workspaceName);
  names.current = workspaceName;
  const notifier = useRef<AttentionNotifier | null>(null);
  notifier.current ??= new AttentionNotifier({
    load: () => read<string[]>(NOTIFIED_KEY, []),
    save: (ids) => write(NOTIFIED_KEY, ids),
    show: (title, body, tag, onClick) => {
      try {
        const shown = new Notification(title, { body, tag, silent: true });
        shown.onclick = () => {
          window.focus();
          onClick();
          shown.close();
        };
        return shown;
      } catch {
        return null;
      }
    },
    beep,
    open: (item) => onOpen.current(item),
  });

  useEffect(() => {
    const leave = () => notifier.current?.closeAll();
    window.addEventListener('pagehide', leave);
    return () => {
      window.removeEventListener('pagehide', leave);
      // The account's view is gone (logout, another login): so are its desktop notices.
      leave();
    };
  }, []);

  useEffect(() => {
    if (!ready) return;
    notifier.current?.update(items, (i) => names.current(i), {
      ...settings,
      hidden: document.hidden,
      permission: notificationPermission(),
    });
  }, [items, ready, settings]);

  const change = (next: NotifySettings) => {
    write(SETTINGS_KEY, next);
    setSettings(next);
  };
  return { settings, change };
}
