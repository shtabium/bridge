export const checkoutStyles = `.overlay[data-view="Top up"] .dialog.checkout-view{display:flex;flex-direction:column;gap:14px;min-width:0;overflow-y:auto;padding-bottom:4px}
.popup.popup[data-secondary-view="Top up"]{height:auto;padding:0;gap:0;transition:none!important}
.popup[data-secondary-view="Top up"]>[inert]{display:none}
.popup[data-secondary-view="Top up"]>.overlay{position:relative;inset:auto;flex:0 1 auto;padding:18px var(--panel-padding)}
.popup[data-secondary-view="Top up"]>.overlay.checkout-panel-mode{flex:1 1 auto;min-height:0}
.popup[data-secondary-view="Top up"]>.overlay.checkout-panel-mode{height:auto;overflow:visible}
.popup[data-secondary-view="Top up"]>.overlay.checkout-panel-mode>.dialog{flex:0 0 auto;min-height:0;overflow:visible}
.popup[data-secondary-view="Top up"]>.overlay.checkout-panel-mode>.view-navigation{margin-top:auto}
.overlay[data-view="Top up"]>.dialog{flex:1 1 auto}
.popup[data-secondary-view="Top up"]:has(>.overlay[data-checkout-status]){height:min(var(--bridge-main-height),var(--bridge-available-height))}
.popup[data-secondary-view="Top up"]>.overlay[data-checkout-status]{flex:1 1 0;min-height:0}
.overlay[data-checkout-status] .checkout-content{display:flex;flex:1 0 auto;flex-direction:column;gap:clamp(12px,2vh,20px)}
.overlay[data-checkout-status] .checkout-progress{padding:0 4px}
.overlay[data-checkout-status] .checkout-result{gap:clamp(12px,2vh,20px);margin-block:auto}
.overlay[data-checkout-status] .checkout-heading{align-items:center;padding:14px;border:1px solid var(--bridge-line);border-radius:14px}
.overlay[data-checkout-status] .checkout-mark{width:42px;height:42px}
.overlay[data-checkout-status] .checkout-heading h3{font-size:16px}
.overlay[data-checkout-status] .checkout-heading p{font-size:12px}
.overlay[data-checkout-status] .checkout-summary{padding-block:16px}
.checkout-view .dialog-title{margin-bottom:0}
.checkout-content,.checkout-result{display:grid;gap:10px}
.topup-header-actions{display:flex;flex-wrap:wrap;justify-content:flex-end;gap:2px}
.topup-orders-control{position:relative;display:inline-flex}
.topup-orders-control button:disabled{opacity:.5;cursor:default;pointer-events:none}
.topup-orders-hint{position:absolute;inset:0;border-radius:999px;cursor:default}
.topup-orders-hint:focus-visible{outline:2px solid var(--bridge-muted);outline-offset:2px}
.topup-order-actions{display:flex;align-items:center;justify-content:space-between;flex-wrap:wrap;gap:8px;color:var(--bridge-muted);font-size:11px}
.dialog .topup-order-action{border:1px solid var(--bridge-line);background:var(--bridge-bg);color:var(--bridge-fg)}
.dialog .topup-order-action:hover{background:var(--bridge-hover)}

.overlay[data-view="Top up"] .view-navigation .checkout-payment-actions{display:flex;flex:1 1 min(43%,250px);justify-content:flex-end;align-items:stretch;gap:6px;min-width:0;margin-inline-start:auto}
.overlay[data-view="Top up"] .checkout-payment-actions .checkout-primary{flex:1 1 auto;width:auto;height:auto;min-height:34px}
.checkout-payment-actions .checkout-back-to-amount{flex:0 1 auto;min-width:0;padding:6px 10px;border:1px solid var(--bridge-line);border-radius:999px;color:var(--bridge-fg);background:transparent;font-size:12px;line-height:1.2}
.checkout-payment-actions .checkout-back-to-amount:hover{background:var(--bridge-hover)}
.checkout-payment-actions .checkout-back-to-amount:disabled{opacity:.5}
.overlay[data-view="Top up"] .view-navigation .checkout-payment-actions:has(.checkout-back-to-amount[hidden]){flex:0 0 50%}
@container(max-width:520px){.overlay[data-view="Top up"] .view-navigation .checkout-payment-actions{flex-basis:100%}}
@container(max-width:460px){.overlay[data-view="Top up"] .view-navigation .checkout-payment-actions:has(.checkout-back-to-amount[hidden]){flex-basis:100%}}

.checkout-progress{display:flex;gap:0;list-style:none;margin:0;padding:0;color:var(--bridge-muted);counter-reset:checkout-step}
.checkout-progress li{display:flex;flex:1;align-items:center;gap:6px;min-width:0;font-size:10px;line-height:1.4;counter-increment:checkout-step}
.checkout-progress li:before{content:counter(checkout-step);display:grid;place-items:center;flex:none;width:20px;height:20px;border:1px solid var(--bridge-line);border-radius:50%;font-size:10px;font-variant-numeric:tabular-nums}
.checkout-progress li:not(:last-child):after{content:"";height:1px;background:var(--bridge-line);flex:1;margin:0 8px}
.checkout-progress li[aria-current=step]{color:var(--bridge-fg)}
.checkout-progress li[aria-current=step]:before{color:var(--bridge-bg);background:var(--bridge-fg);border-color:var(--bridge-fg)}
.checkout-progress li.is-complete:before{content:"✓";color:var(--checkout-success,#83cfa5);border-color:color-mix(in srgb,var(--checkout-success,#83cfa5) 36%,transparent)}
.checkout-heading{display:flex;gap:12px;align-items:flex-start;padding-top:2px}
.checkout-mark{display:grid;place-items:center;flex:none;width:36px;height:36px;border-radius:12px;background:var(--bridge-card);color:var(--bridge-fg);font-size:22px;line-height:1}
.checkout-view[data-tone=success] .checkout-mark{color:var(--checkout-success,#83cfa5);background:color-mix(in srgb,var(--checkout-success,#83cfa5) 10%,transparent)}
.checkout-view[data-tone=warning] .checkout-mark{color:var(--checkout-warning,#e5bc86);background:color-mix(in srgb,var(--checkout-warning,#e5bc86) 10%,transparent)}
.checkout-heading>div{min-width:0}.checkout-heading h3{font-size:15px;line-height:1.35;font-weight:600;margin:0 0 5px;outline:0;overflow-wrap:anywhere}
.checkout-heading p{font-size:11px;line-height:1.55;color:var(--bridge-muted);margin:0;overflow-wrap:anywhere}
.checkout-summary{display:grid;grid-template-columns:1fr 1fr;gap:16px;padding:15px 16px;border-radius:16px;background:var(--bridge-card)}
.checkout-summary>div{display:flex;flex-direction:column;gap:5px;min-width:0}
.checkout-summary>div>span{font-size:11px;color:var(--bridge-muted)}.checkout-summary strong{font-size:20px;font-weight:600;line-height:1.3;letter-spacing:-.4px;font-variant-numeric:tabular-nums;overflow-wrap:anywhere}
.checkout-summary .animated-number,.checkout-summary .animated-number.is-changing::before{max-width:100%;white-space:normal;overflow-wrap:anywhere}
.checkout-summary .animated-number>span{max-width:100%}
.checkout-summary[data-inline] .checkout-bonus-slot,.checkout-summary[data-inline] .checkout-payment-status-slot{height:18px;min-height:18px;max-height:18px;overflow:hidden;font-size:12px;line-height:18px}
.checkout-bonus-calculating{display:block;max-width:100%;overflow:hidden;color:var(--bridge-muted);font-size:10px;line-height:18px;text-overflow:ellipsis;white-space:nowrap}
.checkout-credit>strong,.checkout-bonus-slot,.checkout-payment-status-slot{transition:opacity 180ms ease}
.checkout-credit[data-previous]>strong,.checkout-credit[data-previous] .checkout-bonus-slot:not([data-empty]){opacity:.6}
.checkout-bonus-slot[data-empty],.checkout-payment-status-slot[data-empty]{opacity:0;visibility:hidden;transition:opacity 180ms ease,visibility 0s linear 180ms}
.checkout-expiry.is-reserved,.checkout-consent.is-reserved{visibility:hidden}
@media(prefers-reduced-motion:reduce){.checkout-credit>strong,.checkout-bonus-slot,.checkout-payment-status-slot,.checkout-bonus-slot[data-empty],.checkout-payment-status-slot[data-empty]{transition:none}}
.checkout-view .checkout-expiry{margin:-6px 2px 0;color:var(--bridge-muted);font-size:10px;line-height:1.5}
.checkout-consent{display:flex;align-items:flex-start;gap:9px;padding:0 2px;cursor:pointer;color:var(--bridge-muted);font-size:11px;line-height:1.55}
.checkout-view .checkout-consent input[type=checkbox]{appearance:none;position:relative;flex:none;width:18px;height:18px;padding:0;margin:0;border:1.5px solid var(--bridge-muted);border-radius:5px;background:var(--bridge-card);cursor:pointer;transition:background 180ms ease,border-color 180ms ease}
.checkout-view .checkout-consent input[type=checkbox]:hover{border-color:var(--bridge-fg)}
.checkout-view .checkout-consent input[type=checkbox]:checked{background:var(--bridge-fg);border-color:var(--bridge-fg)}
.checkout-view .checkout-consent input[type=checkbox]:before{content:"";position:absolute;top:2px;left:5px;width:5px;height:9px;border:solid var(--bridge-bg);border-width:0 2px 2px 0;border-radius:0;background:none;opacity:0;transform:rotate(45deg) scale(.75);transition:opacity 160ms ease,transform 160ms ease}
.checkout-view .checkout-consent input[type=checkbox]:checked:before{background:none;opacity:1;transform:rotate(45deg) scale(1)}
.checkout-view .checkout-consent input[type=checkbox]:focus-visible{outline:2px solid var(--bridge-muted);outline-offset:3px}
.checkout-consent a{color:var(--bridge-fg);text-decoration:underline;text-underline-offset:3px}.checkout-consent a:hover{color:var(--bridge-muted)}
.checkout-secondary{display:flex;gap:6px 16px;flex-wrap:wrap;margin-top:auto;padding:0 2px}
.checkout-secondary .checkout-text-action{padding:4px 0;border:0;border-radius:4px;color:var(--bridge-muted);font-size:11px;background:transparent;text-underline-offset:3px}
.checkout-secondary .checkout-text-action:hover{color:var(--bridge-fg);background:transparent;text-decoration:underline}
.checkout-recovery{display:grid;gap:6px}.checkout-recovery-item{display:grid;grid-template-columns:minmax(0,1fr) auto;gap:3px 12px;padding:12px;border-radius:12px;background:var(--bridge-card);text-align:left}.checkout-recovery-item strong{font-size:13px;overflow-wrap:anywhere}.checkout-recovery-item>span{font-size:10px;color:var(--bridge-muted)}.checkout-recovery-item>span:last-child{grid-column:2;grid-row:1/3;align-self:center;color:var(--bridge-fg)}
.checkout-view button:focus-visible,.checkout-consent a:focus-visible{outline:2px solid var(--bridge-muted);outline-offset:3px}
:host([data-theme=light]) :is(.checkout-view,.topup-view){--checkout-success:#286a46;--checkout-warning:#88602a}
@container(max-width:380px){.checkout-progress li{font-size:9px;gap:4px}.checkout-progress li:not(:last-child):after{margin:0 4px}.checkout-summary{padding:12px;gap:10px}.checkout-summary strong{font-size:17px}.checkout-heading h3{font-size:14px}.checkout-heading{gap:9px}}
.overlay[data-view="Top up"] .view-navigation{flex-wrap:wrap-reverse}
@container(max-width:460px){
  .overlay[data-view="Top up"] .view-navigation .view-action{flex-basis:100%;width:100%}
}
.overlay[data-view="Top up"] .dialog.checkout-view .checkout-heading h3{color:var(--bridge-fg)}
.overlay[data-view="Top up"] .dialog.checkout-view .checkout-secondary{flex:none;margin-top:0;padding-bottom:4px}
@container(max-width:520px){.panel-footer>.utilities{flex:1 1 100%}.panel-footer .route-actions{margin-left:auto}}
.checkout-diagnostics{font-size:10px;color:var(--bridge-muted)}.checkout-diagnostics summary{cursor:pointer}.checkout-diagnostics p{font-size:10px;line-height:1.6;overflow-wrap:anywhere}
.overlay[data-view="Top up"] .topup-view{display:flex;flex-direction:column;gap:16px}
.popup[data-secondary-view="Top up"].topup-section-fixed{min-height:var(--bridge-main-height)}
.topup-section-expander{display:none;flex:none;width:30px;height:30px;padding:5px;border:1px solid var(--bridge-line);border-radius:9px;background:transparent;color:var(--bridge-muted)}
.topup-section-expander.is-available{display:grid;place-items:center}
.topup-section-expander svg{width:17px;height:17px;transition:transform 180ms ease}
.topup-section-expander[aria-expanded="true"] svg{transform:rotate(180deg)}
.topup-section-content{position:relative;min-height:0;overflow:auto;overscroll-behavior:contain}
.topup-section-content.is-expanded{overflow:visible}
.topup-section-content[data-section="amount"]{overflow:visible}
.topup-section-content[data-section="orders"],.topup-section-content[data-section="history"]{flex:1 1 auto}
.topup-section-motion{will-change:transform,opacity}
@media(prefers-reduced-motion:reduce){.topup-section-expander svg{transition:none}}
.topup-header{display:flex;align-items:center;justify-content:space-between;gap:12px;flex:none}
.topup-header .dialog-title{margin:0;font-size:18px;font-weight:600;line-height:1.3;min-width:0;overflow-wrap:anywhere}
.dialog .topup-history-toggle{display:inline-flex;align-items:center;gap:6px;margin:0;padding:6px 10px;min-height:32px;border-radius:999px;background:transparent;color:var(--bridge-muted);font-size:12px;line-height:1.25;text-align:start}
.dialog .topup-history-toggle:hover,.dialog .topup-history-toggle:focus-visible{background:var(--bridge-card);color:var(--bridge-fg)}
.topup-history-toggle>span{flex:none}.topup-history-toggle svg{display:block;width:17px;height:17px}
.topup-new-panel{display:flex;flex-direction:column;gap:10px;min-width:0;flex:none}
.topup-amount-field{display:flex;align-items:center;justify-content:space-between;gap:12px;font-size:13px;line-height:1.4}
.topup-amount-field{min-height:46px;padding:5px 12px;border-radius:12px;background:var(--bridge-card);border:1px solid transparent;cursor:text}
.topup-amount-field>span:first-child{display:grid;min-width:0;gap:2px}.topup-amount-field small{font-size:10px;color:var(--bridge-muted);overflow-wrap:anywhere}
.topup-amount-field:focus-within{border-color:var(--bridge-muted)}
.topup-amount-field:has(input[aria-invalid=true]){border-color:#b86b6b}
.topup-amount-control{display:flex;align-items:baseline;gap:8px;min-width:0;flex:1 1 50%;color:var(--bridge-muted);justify-content:flex-end;font-size:12px}
.topup-amount-control input,.topup-amount-control input:focus,.topup-amount-control input:focus-visible{appearance:none;outline:0;min-width:0;width:100%;margin:0;padding:0;border:0;border-radius:0;background:transparent;box-shadow:none;color:var(--bridge-fg);font-size:21px;line-height:1.4;font-weight:600;font-variant-numeric:tabular-nums;text-align:end}
.topup-quick-amounts{display:grid;gap:7px}
.topup-preset-heading{display:flex;justify-content:space-between;flex-wrap:wrap;gap:4px 12px;color:var(--bridge-muted);font-size:11px}
.topup-preset-heading>span+span{color:var(--checkout-warning,#e5bc86)}
.topup-presets{display:grid;grid-template-columns:repeat(4,minmax(0,1fr));gap:8px}
.dialog .topup-presets button{display:flex;flex-direction:column;align-items:center;justify-content:center;gap:5px;min-width:0;min-height:68px;margin:0;padding:7px 6px;border:1px solid transparent;border-radius:13px;background:var(--bridge-card);line-height:1.25;font-variant-numeric:tabular-nums;text-align:center;overflow-wrap:anywhere}
.topup-preset-values{display:flex;align-items:baseline;justify-content:center;flex-wrap:wrap;gap:0 5px}
.topup-preset-values>span{color:var(--bridge-muted);font-size:11px}
.topup-presets strong{font-size:16px;font-weight:650}
.topup-bonus,.checkout-bonus{color:var(--checkout-success,#83cfa5);font-variant-numeric:tabular-nums;font-weight:600}
.topup-bonus{padding:2px 6px;border-radius:999px;background:color-mix(in srgb,var(--checkout-success,#83cfa5) 13%,transparent);font-size:11px}
.checkout-bonus{align-self:start;font-size:12px;overflow-wrap:anywhere}
@container(max-width:520px){
  .topup-preset-values{display:grid;gap:2px}
  .topup-preset-values .topup-preset-arrow{display:none}
}
.dialog .topup-presets button:hover{background:var(--bridge-hover)}
.dialog .topup-presets button[aria-pressed=true]{border-color:var(--bridge-muted);background:var(--bridge-hover);font-weight:650}
.topup-view button:focus-visible{outline:2px solid var(--bridge-muted);outline-offset:2px}
.topup-notice,.topup-history-message{margin:0;color:var(--bridge-muted);font-size:12px;line-height:1.5;overflow-wrap:anywhere}
.topup-notice:empty,.topup-policy-notice:has(p:empty):not(:has(button:not([hidden]))){display:none}
.topup-policy-notice{display:flex;align-items:baseline;flex-wrap:wrap;gap:4px 10px}
.dialog .topup-policy-retry{margin:0;padding:0;background:transparent;text-decoration:underline;text-underline-offset:3px;font-size:12px}
.topup-history{display:grid;align-content:start;gap:10px}
.topup-history-list{display:grid;gap:8px}
.topup-history-item{display:grid;gap:12px;min-width:0;padding:14px 16px;border:1px solid var(--bridge-line);border-radius:16px;background:color-mix(in srgb,var(--bridge-card) 72%,var(--bridge-bg));text-align:start}
.topup-history-meta{display:flex;align-items:center;justify-content:space-between;flex-wrap:wrap;gap:4px 10px;color:var(--bridge-muted);font-size:11px}
.topup-history-state{font-size:12px;font-weight:650;color:var(--bridge-fg)}
.topup-order .topup-history-state{padding:3px 8px;border-radius:999px;background:color-mix(in srgb,var(--bridge-warning,#e5bc86) 12%,transparent);color:var(--bridge-warning,#e5bc86);font-size:11px;font-weight:600}
.topup-order .topup-history-state.is-credited{background:color-mix(in srgb,var(--checkout-success,#83cfa5) 12%,transparent);color:var(--checkout-success,#83cfa5)}
.topup-order .topup-history-state.is-needs_review{background:color-mix(in srgb,var(--checkout-warning,#e5bc86) 12%,transparent);color:var(--checkout-warning,#e5bc86)}
.topup-order time{font-variant-numeric:tabular-nums}
.topup-history-state.is-applied{color:var(--checkout-success,#83cfa5)}
.topup-history-state.is-pending,.topup-history-state.is-unknown{color:var(--checkout-warning,#e5bc86)}
.topup-history-amounts{display:grid;grid-template-columns:repeat(2,minmax(0,1fr));gap:12px;margin:0;padding:10px 12px;border-radius:12px;background:color-mix(in srgb,var(--bridge-bg) 56%,transparent)}
.topup-history-amounts dt,.topup-history-item p{margin:0;color:var(--bridge-muted);font-size:11px;line-height:1.4}
.topup-history-amounts dd{margin:2px 0 0;font-size:16px;font-weight:650;font-variant-numeric:tabular-nums;overflow-wrap:anywhere}
.topup-order-actions{display:flex;align-items:center;justify-content:space-between;flex-wrap:wrap;gap:10px}
.topup-order-actions time{color:var(--bridge-muted);font-size:11px}
.dialog .topup-order-action{margin:0;padding:8px 14px;border:1px solid color-mix(in srgb,var(--bridge-fg) 22%,var(--bridge-line));border-radius:999px;background:transparent;color:var(--bridge-fg);font-size:12px;font-weight:550;white-space:nowrap}
.dialog .topup-order-action:hover{background:var(--bridge-hover);border-color:var(--bridge-muted)}
@container(max-width:520px){.topup-history-amounts{gap:8px;padding:9px}.topup-history-amounts dd{font-size:14px}.topup-history-item{padding:12px}}
.dialog .topup-history-more{justify-self:start;margin:0;padding:7px 10px;border-radius:999px;font-size:12px}
@container(max-width:360px){
  .topup-header .dialog-title{font-size:16px}
  .topup-amount-field{gap:8px}
  .topup-presets{gap:6px}
  .topup-presets strong{font-size:14px}
  .topup-bonus{font-size:10px;padding-inline:4px}
}
.checkout-change-confirmation{display:grid;gap:8px;padding:12px;border:1px solid var(--bridge-line);border-radius:12px;background:var(--bridge-card)}.checkout-change-confirmation strong{font-size:12px}.checkout-change-confirmation p{margin:0;color:var(--bridge-muted);font-size:11px;line-height:1.5}.checkout-confirm-actions{display:flex;justify-content:flex-end;gap:6px}.checkout-confirm-actions button{padding:5px 9px;font-size:11px}.checkout-confirm-primary{background:var(--bridge-hover)}.checkout-confirm-cancel{color:var(--bridge-muted)}
.topup-method .picker-trigger{min-height:40px;height:auto;text-align:start}.topup-method .picker-selection>span{white-space:normal;overflow-wrap:anywhere;line-height:1.35}.picker-menu small:empty{display:none}
`;
