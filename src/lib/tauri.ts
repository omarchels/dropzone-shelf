import { invoke } from '@tauri-apps/api/core';
import { listen, type UnlistenFn } from '@tauri-apps/api/event';
import type {
  DragHoverPayload,
  ImageOutputFormat,
  LocalDropInfo,
  OfficeTargetFormat,
  OutboundDragPayload,
  ShelfItem,
  ToastPayload,
} from '../types/shelf';

export const shelfApi = {
  getItems: () => invoke<ShelfItem[]>('get_shelf_items'),
  addPaths: (paths: string[]) => invoke<ShelfItem[]>('add_paths', { paths }),
  addTextSnippet: (text: string) => invoke<ShelfItem[]>('add_text_snippet', { text }),
  pasteFromClipboard: () => invoke<ShelfItem[]>('paste_from_clipboard'),
  pickFiles: () => invoke<ShelfItem[]>('pick_files'),
  removeItems: (itemIds: string[]) => invoke<ShelfItem[]>('remove_items', { itemIds }),
  clearShelf: () => invoke<ShelfItem[]>('clear_shelf'),
  openItemLocation: (path: string) => invoke<void>('open_item_location', { path }),
  setPinned: (pinned: boolean) => invoke<boolean>('set_pinned', { pinned }),
  setAutoHidePaused: (paused: boolean) => invoke<void>('set_auto_hide_paused', { paused }),
  getPinned: () => invoke<boolean>('get_pinned'),
  hideShelf: () => invoke<void>('hide_shelf'),
  webviewReady: () => invoke<void>('webview_ready'),
  prepareOutboundDrag: (itemIds: string[]) =>
    invoke<OutboundDragPayload>('prepare_outbound_drag', { itemIds }),
  finishOutboundDrag: () => invoke<void>('finish_outbound_drag'),
  quickZip: (itemIds: string[]) => invoke<ShelfItem>('quick_zip', { itemIds }),
  quickCompressImages: (itemIds: string[], format: ImageOutputFormat, quality: number) =>
    invoke<ShelfItem[]>('quick_compress_images', { itemIds, format, quality }),
  quickMergePdfs: (itemIds: string[]) => invoke<ShelfItem>('quick_merge_pdfs', { itemIds }),
  quickStripMetadata: (itemIds: string[]) =>
    invoke<ShelfItem[]>('quick_strip_metadata', { itemIds }),
  quickOcrImage: (itemId: string) => invoke<ShelfItem>('quick_ocr_image', { itemId }),
  quickImagesToPdf: (itemIds: string[]) => invoke<ShelfItem>('quick_images_to_pdf', { itemIds }),
  quickPdfToImages: (itemIds: string[]) => invoke<ShelfItem[]>('quick_pdf_to_images', { itemIds }),
  quickConvertOffice: (itemIds: string[], targetFormat: OfficeTargetFormat) =>
    invoke<ShelfItem[]>('quick_convert_office', { itemIds, targetFormat }),
  startLocalDrop: (pin?: string | null, burnAfterDownload?: boolean, useHttps?: boolean) =>
    invoke<LocalDropInfo>('start_local_drop', {
      pin: pin || null,
      burnAfterDownload: Boolean(burnAfterDownload),
      useHttps: useHttps ?? true,
    }),
  stopLocalDrop: () => invoke<LocalDropInfo>('stop_local_drop'),
  getLocalDropStatus: () => invoke<LocalDropInfo>('get_local_drop_status'),

  onShelfUpdated: (cb: (items: ShelfItem[]) => void): Promise<UnlistenFn> =>
    listen<ShelfItem[]>('shelf:updated', (event) => cb(event.payload)),

  onDragHover: (cb: (payload: DragHoverPayload) => void): Promise<UnlistenFn> =>
    listen<DragHoverPayload>('shelf:drag-hover', (event) => cb(event.payload)),

  onToast: (cb: (payload: ToastPayload) => void): Promise<UnlistenFn> =>
    listen<ToastPayload>('shelf:toast', (event) => cb(event.payload)),

  onLocalDropUpdated: (cb: (payload: LocalDropInfo) => void): Promise<UnlistenFn> =>
    listen<LocalDropInfo>('local-drop:updated', (event) => cb(event.payload)),
};
