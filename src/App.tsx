import { MotionConfig } from 'framer-motion';
import { DropOverlay } from './components/DropOverlay';
import { LocalDropModal } from './components/LocalDropModal';
import { QuickActionsBar } from './components/QuickActionsBar';
import { ShelfHeader } from './components/ShelfHeader';
import { ShelfList } from './components/ShelfList';
import { ToastContainer } from './components/ToastContainer';
import { useShelf } from './hooks/useShelf';

export function App() {
  const {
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
  } = useShelf();

  const handleCopySnippet = async (text: string) => {
    try {
      await navigator.clipboard.writeText(text);
      pushToast({ kind: 'success', message: 'Текст скопирован в буфер' });
    } catch {
      pushToast({ kind: 'error', message: 'Не удалось скопировать текст' });
    }
  };

  return (
    <MotionConfig reducedMotion="user">
      <div className="relative w-screen h-screen flex flex-col rounded-[28px] bg-[#110D09]/70 bg-gradient-to-b from-amber-400/[0.06] via-transparent to-transparent border border-white/[0.14] shadow-[inset_0_1px_0_0_rgba(255,255,255,0.28)] overflow-hidden">
        <ShelfHeader
          itemCount={items.length}
          pinned={pinned}
          localDropRunning={localDrop.running}
          onTogglePin={togglePinned}
          onOpenLocalDrop={() => void openLocalDrop()}
          onClear={clearShelf}
          onHide={hideShelf}
        />

        <ShelfList
          items={items}
          selectedIds={selectedIds}
          draggingIds={draggingIds}
          processingIds={processingIds}
          onSelectItem={handleSelectItem}
          onStartDrag={(id) => void startOutboundDrag(id)}
          onClearSelection={clearSelection}
          onRemoveItem={(id) => void removeItems([id])}
          onOpenLocation={(path) => void openItemLocation(path)}
          onCopySnippet={(text) => void handleCopySnippet(text)}
          onPickFiles={() => void pickFiles()}
        />

        <ToastContainer toasts={toasts} />
        <DropOverlay visible={isDragHover} />
        <LocalDropModal
          open={localDropModalOpen}
          starting={startingLocalDrop}
          info={localDrop}
          onStart={(pin, burn, useHttps) => void startLocalDrop(pin, burn, useHttps)}
          onMinimize={() => setLocalDropModalOpen(false)}
          onStop={() => void stopLocalDrop()}
        />

        <QuickActionsBar
          items={items}
          selectedIds={selectedIds}
          busyAction={busyAction}
          onSetAutoHidePaused={setAutoHidePaused}
          onZip={(ids) => void runQuickZip(ids)}
          onCompressImages={(ids, fmt, q) => void runQuickCompressImages(ids, fmt, q)}
          onMergePdfs={(ids) => void runQuickMergePdfs(ids)}
          onStripMetadata={(ids) => void runQuickStripMetadata(ids)}
          onOcrImage={(id) => void runQuickOcrImage(id)}
          onImagesToPdf={(ids) => void runQuickImagesToPdf(ids)}
          onPdfToImages={(ids) => void runQuickPdfToImages(ids)}
          onConvertOffice={(ids, fmt) => void runQuickConvertOffice(ids, fmt)}
        />
      </div>
    </MotionConfig>
  );
}

export default App;
