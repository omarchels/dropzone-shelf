import { useCallback, useEffect, useRef, useState, type MouseEvent } from 'react';
import { startDrag } from '@crabnebula/tauri-plugin-drag';
import { shelfApi } from '../lib/tauri';
import type {
  ImageOutputFormat,
  LocalDropInfo,
  OfficeTargetFormat,
  QuickActionBusy,
  ShelfItem,
  ToastItem,
  ToastPayload,
} from '../types/shelf';

export function useShelf() {
  const [items, setItems] = useState<ShelfItem[]>([]);
  const [selectedIds, setSelectedIds] = useState<Set<string>>(new Set());
  const [pinned, setPinnedState] = useState(false);
  const [isDragHover, setIsDragHover] = useState(false);
  const [draggingIds, setDraggingIds] = useState<Set<string>>(new Set());
  const [busyAction, setBusyAction] = useState<QuickActionBusy>(null);
  const [processingIds, setProcessingIds] = useState<Set<string>>(new Set());
  const [localDrop, setLocalDrop] = useState<LocalDropInfo>({
    running: false,
    url: null,
    qrSvg: null,
    expiresAt: null,
    uploadedCount: 0,
    httpsEnabled: false,
    pinEnabled: false,
    burnAfterDownload: false,
    deviceLocked: false,
  });
  const [localDropModalOpen, setLocalDropModalOpen] = useState(false);
  const [startingLocalDrop, setStartingLocalDrop] = useState(false);
  const [toasts, setToasts] = useState<ToastItem[]>([]);
  const lastSelectedIdRef = useRef<string | null>(null);

  const pushToast = useCallback((payload: ToastPayload) => {
    const id = `${Date.now()}-${Math.random().toString(36).slice(2, 7)}`;
    setToasts((prev) => [...prev.slice(-2), { ...payload, id }]);
    window.setTimeout(() => {
      setToasts((prev) => prev.filter((t) => t.id !== id));
    }, 3000);
  }, []);

  useEffect(() => {
    let active = true;
    const unlisteners: Array<() => void> = [];

    const preventNav = (e: DragEvent) => {
      e.preventDefault();
    };
    window.addEventListener('dragover', preventNav);
    window.addEventListener('drop', preventNav);

    async function init() {
      try {
        const [initialItems, initialPinned, initialLocalDrop] = await Promise.all([
          shelfApi.getItems(),
          shelfApi.getPinned(),
          shelfApi.getLocalDropStatus(),
        ]);
        if (!active) return;
        setItems(initialItems);
        setPinnedState(initialPinned);
        setLocalDrop(initialLocalDrop);
      } catch (err) {
        console.error('Failed to initialize shelf state:', err);
      }

      const u1 = await shelfApi.onShelfUpdated((updated) => {
        if (!active) return;
        setItems(updated);
        setSelectedIds((prev) => {
          const validIds = new Set(updated.map((i) => i.id));
          const next = new Set<string>();
          prev.forEach((id) => {
            if (validIds.has(id)) next.add(id);
          });
          return next;
        });
      });
      const u2 = await shelfApi.onDragHover((payload) => {
        if (active) setIsDragHover(payload.active);
      });
      const u3 = await shelfApi.onToast((payload) => {
        if (active) pushToast(payload);
      });
      const u4 = await shelfApi.onLocalDropUpdated((payload) => {
        if (!active) return;
        setLocalDrop(payload);
        if (!payload.running) {
          setLocalDropModalOpen(false);
        }
      });
      unlisteners.push(u1, u2, u3, u4);

      window.requestAnimationFrame(() => {
        window.requestAnimationFrame(() => {
          if (active) {
            void shelfApi.webviewReady();
          }
        });
      });
    }

    init();

    return () => {
      active = false;
      window.removeEventListener('dragover', preventNav);
      window.removeEventListener('drop', preventNav);
      unlisteners.forEach((fn) => fn());
    };
  }, [pushToast]);

  const handleSelectItem = useCallback(
    (id: string, e: MouseEvent) => {
      if (e.shiftKey && lastSelectedIdRef.current) {
        const startIdx = items.findIndex((i) => i.id === lastSelectedIdRef.current);
        const endIdx = items.findIndex((i) => i.id === id);
        if (startIdx !== -1 && endIdx !== -1) {
          const [from, to] = startIdx < endIdx ? [startIdx, endIdx] : [endIdx, startIdx];
          const rangeIds = items.slice(from, to + 1).map((i) => i.id);
          setSelectedIds((prev) => {
            const next = e.ctrlKey || e.metaKey ? new Set(prev) : new Set<string>();
            rangeIds.forEach((rid) => next.add(rid));
            return next;
          });
          return;
        }
      }

      if (e.ctrlKey || e.metaKey) {
        setSelectedIds((prev) => {
          const next = new Set(prev);
          if (next.has(id)) {
            next.delete(id);
          } else {
            next.add(id);
          }
          return next;
        });
        lastSelectedIdRef.current = id;
        return;
      }

      setSelectedIds((prev) => {
        if (prev.size === 1 && prev.has(id)) {
          return prev;
        }
        return new Set([id]);
      });
      lastSelectedIdRef.current = id;
    },
    [items],
  );

  const clearSelection = useCallback(() => {
    setSelectedIds(new Set());
    lastSelectedIdRef.current = null;
  }, []);

  const removeItems = useCallback(async (ids: string[]) => {
    if (ids.length === 0) return;
    await shelfApi.removeItems(ids);
  }, []);

  const clearShelf = useCallback(async () => {
    await shelfApi.clearShelf();
    setSelectedIds(new Set());
  }, []);

  const togglePinned = useCallback(async () => {
    const next = await shelfApi.setPinned(!pinned);
    setPinnedState(next);
    pushToast({
      kind: 'info',
      message: next ? 'Полка закреплена поверх окон' : 'Автоскрытие включено',
    });
  }, [pinned, pushToast]);

  const pasteFromClipboard = useCallback(async () => {
    try {
      await shelfApi.pasteFromClipboard();
    } catch (err) {
      pushToast({ kind: 'error', message: String(err) });
    }
  }, [pushToast]);

  const pickFiles = useCallback(async () => {
    try {
      await shelfApi.pickFiles();
    } catch (err) {
      pushToast({ kind: 'error', message: String(err) });
    }
  }, [pushToast]);

  const openItemLocation = useCallback(
    async (path: string) => {
      try {
        await shelfApi.openItemLocation(path);
      } catch (err) {
        pushToast({ kind: 'error', message: String(err) });
      }
    },
    [pushToast],
  );

  const hideShelf = useCallback(() => {
    void shelfApi.hideShelf();
  }, []);

  const startOutboundDrag = useCallback(
    async (primaryId: string) => {
      const targetIds = selectedIds.has(primaryId)
        ? items.filter((i) => selectedIds.has(i.id)).map((i) => i.id)
        : [primaryId];

      if (!selectedIds.has(primaryId)) {
        setSelectedIds(new Set([primaryId]));
        lastSelectedIdRef.current = primaryId;
      }

      if (targetIds.length === 0) return;

      setDraggingIds(new Set(targetIds));
      try {
        const payload = await shelfApi.prepareOutboundDrag(targetIds);
        await startDrag(
          {
            item: payload.paths,
            icon: payload.icon,
            mode: 'copy',
          },
          () => {
            void shelfApi.finishOutboundDrag();
          },
        );
      } catch (err) {
        pushToast({ kind: 'error', message: String(err) });
      } finally {
        setDraggingIds(new Set());
        void shelfApi.finishOutboundDrag();
      }
    },
    [items, selectedIds, pushToast],
  );

  const setAutoHidePaused = useCallback((paused: boolean) => {
    void shelfApi.setAutoHidePaused(paused);
  }, []);

  const runQuickZip = useCallback(
    async (targetIds: string[]) => {
      if (busyAction) return;
      setBusyAction('zip');
      setProcessingIds(new Set(targetIds));
      try {
        await shelfApi.quickZip(targetIds);
      } catch (err) {
        pushToast({ kind: 'error', message: String(err) });
      } finally {
        setBusyAction(null);
        setProcessingIds(new Set());
      }
    },
    [busyAction, pushToast],
  );

  const runQuickCompressImages = useCallback(
    async (targetIds: string[], format: ImageOutputFormat, quality: number) => {
      if (busyAction) return;
      setBusyAction('compress');
      setProcessingIds(new Set(targetIds));
      try {
        await shelfApi.quickCompressImages(targetIds, format, quality);
      } catch (err) {
        pushToast({ kind: 'error', message: String(err) });
      } finally {
        setBusyAction(null);
        setProcessingIds(new Set());
      }
    },
    [busyAction, pushToast],
  );

  const runQuickMergePdfs = useCallback(
    async (targetIds: string[]) => {
      if (busyAction) return;
      setBusyAction('pdf');
      setProcessingIds(new Set(targetIds));
      try {
        await shelfApi.quickMergePdfs(targetIds);
      } catch (err) {
        pushToast({ kind: 'error', message: String(err) });
      } finally {
        setBusyAction(null);
        setProcessingIds(new Set());
      }
    },
    [busyAction, pushToast],
  );

  const runQuickStripMetadata = useCallback(
    async (targetIds: string[]) => {
      if (busyAction) return;
      setBusyAction('strip');
      setProcessingIds(new Set(targetIds));
      try {
        await shelfApi.quickStripMetadata(targetIds);
      } catch (err) {
        pushToast({ kind: 'error', message: String(err) });
      } finally {
        setBusyAction(null);
        setProcessingIds(new Set());
      }
    },
    [busyAction, pushToast],
  );

  const runQuickOcrImage = useCallback(
    async (itemId: string) => {
      if (busyAction) return;
      setBusyAction('ocr');
      setProcessingIds(new Set([itemId]));
      try {
        await shelfApi.quickOcrImage(itemId);
      } catch (err) {
        pushToast({ kind: 'error', message: String(err) });
      } finally {
        setBusyAction(null);
        setProcessingIds(new Set());
      }
    },
    [busyAction, pushToast],
  );

  const runQuickImagesToPdf = useCallback(
    async (targetIds: string[]) => {
      if (busyAction) return;
      setBusyAction('convert');
      setProcessingIds(new Set(targetIds));
      try {
        await shelfApi.quickImagesToPdf(targetIds);
      } catch (err) {
        pushToast({ kind: 'error', message: String(err) });
      } finally {
        setBusyAction(null);
        setProcessingIds(new Set());
      }
    },
    [busyAction, pushToast],
  );

  const runQuickPdfToImages = useCallback(
    async (targetIds: string[]) => {
      if (busyAction) return;
      setBusyAction('convert');
      setProcessingIds(new Set(targetIds));
      try {
        await shelfApi.quickPdfToImages(targetIds);
      } catch (err) {
        pushToast({ kind: 'error', message: String(err) });
      } finally {
        setBusyAction(null);
        setProcessingIds(new Set());
      }
    },
    [busyAction, pushToast],
  );

  const runQuickConvertOffice = useCallback(
    async (targetIds: string[], targetFormat: OfficeTargetFormat) => {
      if (busyAction) return;
      setBusyAction('convert');
      setProcessingIds(new Set(targetIds));
      try {
        await shelfApi.quickConvertOffice(targetIds, targetFormat);
      } catch (err) {
        pushToast({ kind: 'error', message: String(err) });
      } finally {
        setBusyAction(null);
        setProcessingIds(new Set());
      }
    },
    [busyAction, pushToast],
  );

  const openLocalDrop = useCallback(() => {
    setLocalDropModalOpen(true);
  }, []);

  const startLocalDrop = useCallback(
    async (pin: string | null, burnAfterDownload: boolean, useHttps = true) => {
      setStartingLocalDrop(true);
      try {
        const info = await shelfApi.startLocalDrop(pin, burnAfterDownload, useHttps);
        setLocalDrop(info);
      } catch (err) {
        pushToast({ kind: 'error', message: String(err) });
      } finally {
        setStartingLocalDrop(false);
      }
    },
    [pushToast],
  );

  const stopLocalDrop = useCallback(async () => {
    try {
      const stopped = await shelfApi.stopLocalDrop();
      setLocalDrop(stopped);
      setLocalDropModalOpen(false);
      pushToast({ kind: 'info', message: 'Local Drop остановлен' });
    } catch (err) {
      pushToast({ kind: 'error', message: String(err) });
    }
  }, [pushToast]);

  useEffect(() => {
    const onKeyDown = (e: KeyboardEvent) => {
      const mod = e.ctrlKey || e.metaKey;
      if (mod && (e.code === 'KeyA' || e.key.toLowerCase() === 'a')) {
        e.preventDefault();
        setSelectedIds(new Set(items.map((i) => i.id)));
      } else if (mod && (e.code === 'KeyV' || e.key.toLowerCase() === 'v')) {
        e.preventDefault();
        void pasteFromClipboard();
      } else if (e.key === 'Delete' && selectedIds.size > 0) {
        e.preventDefault();
        void removeItems(Array.from(selectedIds));
      } else if (e.key === 'Escape') {
        if (selectedIds.size > 0) {
          clearSelection();
        } else {
          hideShelf();
        }
      }
    };

    const onPaste = (e: ClipboardEvent) => {
      e.preventDefault();
      void pasteFromClipboard();
    };

    window.addEventListener('keydown', onKeyDown);
    window.addEventListener('paste', onPaste);
    return () => {
      window.removeEventListener('keydown', onKeyDown);
      window.removeEventListener('paste', onPaste);
    };
  }, [items, selectedIds, pasteFromClipboard, removeItems, clearSelection, hideShelf]);

  return {
    items,
    selectedIds,
    draggingIds,
    processingIds,
    busyAction,
    localDrop,
    localDropModalOpen,
    startingLocalDrop,
    setLocalDropModalOpen,
    openLocalDrop,
    startLocalDrop,
    stopLocalDrop,
    pinned,
    isDragHover,
    toasts,
    pushToast,
    handleSelectItem,
    clearSelection,
    removeItems,
    clearShelf,
    togglePinned,
    pasteFromClipboard,
    pickFiles,
    openItemLocation,
    hideShelf,
    startOutboundDrag,
    setAutoHidePaused,
    runQuickZip,
    runQuickCompressImages,
    runQuickMergePdfs,
    runQuickStripMetadata,
    runQuickOcrImage,
    runQuickImagesToPdf,
    runQuickPdfToImages,
    runQuickConvertOffice,
  };
}
