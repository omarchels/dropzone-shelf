export type ShelfItemKind =
  | 'file'
  | 'directory'
  | 'image'
  | 'pdf'
  | 'archive'
  | 'textSnippet';

export interface ShelfItem {
  id: string;
  name: string;
  path: string | null;
  isTemp: boolean;
  kind: ShelfItemKind;
  sizeBytes: number;
  extension: string | null;
  mimeType: string;
  thumbnailDataUrl: string | null;
  textPreview: string | null;
  fullText: string | null;
  addedAt: number;
}

export interface DragHoverPayload {
  active: boolean;
}

export interface ToastPayload {
  kind: 'info' | 'success' | 'error';
  message: string;
}

export interface ToastItem extends ToastPayload {
  id: string;
}

export interface OutboundDragPayload {
  paths: string[];
  icon: string;
}

export type ImageOutputFormat = 'webp' | 'jpeg';

export type OfficeTargetFormat = 'pdf' | 'docx';

export type QuickActionBusy = 'zip' | 'compress' | 'pdf' | 'strip' | 'ocr' | 'convert' | null;

export interface LocalDropInfo {
  running: boolean;
  url: string | null;
  qrSvg: string | null;
  expiresAt: number | null;
  uploadedCount: number;
  httpsEnabled: boolean;
  pinEnabled: boolean;
  burnAfterDownload: boolean;
  deviceLocked: boolean;
}
