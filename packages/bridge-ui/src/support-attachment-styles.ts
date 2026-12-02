export const supportAttachmentStyles = `
.support-attachment{display:flex;flex-direction:column;gap:5px;min-width:0;max-width:100%;overflow:hidden}
.support-media-preview{display:block;box-sizing:border-box;flex:none;width:auto;height:auto;min-width:0;max-width:100%;max-height:min(40vh,240px);object-fit:contain;border-radius:8px}
.support-media-icon{width:48px;height:48px;object-fit:contain}
.support-attachment .support-attachment-link{display:grid;grid-template-columns:28px minmax(0,1fr);align-items:center;gap:8px;width:100%;max-width:100%;margin:0;padding:6px 8px;border:1px solid var(--bridge-line,var(--launcher-line));border-radius:9px;background:transparent;color:inherit;font:inherit;text-align:left;text-decoration:none;cursor:pointer}
.support-attachment .support-attachment-link:hover:not(:disabled){background:var(--bridge-hover,var(--launcher-hover))}
.support-attachment-link>svg{box-sizing:border-box;width:28px;height:28px;padding:5px;border-radius:7px;background:color-mix(in srgb,currentColor 9%,transparent);fill:none;stroke:currentColor;stroke-width:1.4;stroke-linecap:round;stroke-linejoin:round}
.support-attachment-link>span{display:grid;gap:1px;min-width:0}
.support-attachment-link strong{overflow:hidden;text-overflow:ellipsis;white-space:nowrap;font-size:12px;font-weight:600}
.support-attachment-link small,.support-download-status{color:var(--bridge-muted,var(--launcher-muted));font-size:10px;line-height:1.4}
.support-attachment-link:focus-visible{outline:2px solid currentColor;outline-offset:2px}
.support-attachment-link:disabled{opacity:.65;cursor:default}
.support-download-status:empty{position:absolute}
.support-download-status[data-failed=true]{color:var(--bridge-danger,var(--launcher-support-error))}
`;
