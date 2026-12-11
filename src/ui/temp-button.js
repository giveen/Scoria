(() => {
'use strict';

// The sidebar's temporary-chat button: an eye closed by a line, for a chat that leaves nothing behind. It is drawn on the
// same 60 grid, in the same weight and the same span as the plus beside it, so the two read as one row; the line crosses
// the eye and stops at its edge rather than running past it.
const EYE_CLOSED = `
 <svg class="icon" xmlns="http://www.w3.org/2000/svg" viewBox="30 30 60 60" fill="none" stroke="currentColor" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true">
  <g class="glyph eye-closed" stroke-width="var(--icon-stroke, 5.5)">
   <path d="M39.5 60c6-9 13.2-13.5 20.5-13.5S74.5 51 80.5 60c-6 9-13.2 13.5-20.5 13.5S45.5 69 39.5 60z"/>
   <circle class="pupil" cx="60" cy="60" r="5.5"/>
   <path class="lid" d="M46 46l28 28"/>
  </g>
 </svg>`;

// An IconButton with the same press as the add button beside it.
class TempButton extends IconButton {
 constructor() {
  super(EYE_CLOSED, {});
 }
 defaultLabel() { return I18n.t('chat.temporary.new'); }
 activate(e) { this.dispatchEvent(new CustomEvent('temp', { bubbles: true, composed: true, detail: { keyboard: e.detail === 0 } })); }
}
if (!customElements.get('temp-button')) customElements.define('temp-button', TempButton);
})();
