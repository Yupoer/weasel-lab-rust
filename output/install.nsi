; Side-by-side product source is present; packaging remains fail-closed.
; Original upstream script auto-uninstalled the old product and deleted SOFTWARE\Rime.
; A manifest-driven Lab installer/uninstaller must pass isolated runtime gates first.
!error "Weasel Lab installer is blocked: validated payload/snapshot and coexistence tests are required. See SIDE_BY_SIDE.md."