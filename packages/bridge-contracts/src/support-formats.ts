/** HelpDesk widget limits shared by the support composer and Launcher. */
export const SUPPORT_LIMITS = Object.freeze({
  maxMessageCharacters: 20000,
  maxAttachmentsPerMessage: 10,
  maxAttachmentBytes: 150 * 1024 * 1024,
  maxTotalAttachmentBytes: 150 * 1024 * 1024,
} as const);
export const supportWidgetExtensions = [
  "png",
  "jpg",
  "jpeg",
  "gif",
  "webp",
  "pdf",
  "docx",
  "txt",
  "md",
  "csv",
];
