; SPDX-License-Identifier: Unlicense

; DMG Mode 3 -> 0 probe. Rows are SCX 0..7. Columns are
; WX=7 STAT, WX=7 IF, WX=0 STAT, WX=0 IF.
; REFERENCE 0: restart the LCD and count from its enable write.
; REFERENCE 1: restart the LCD and count from the line 1 Mode 2 handler.
; REFERENCE 2: let the LCD settle for one frame, then use the same handler.
IF !DEF(REFERENCE)
    DEF REFERENCE EQU 0
ENDC
ASSERT REFERENCE >= 0 && REFERENCE <= 2
DEF rIF   EQU $ff0f
DEF rLCDC EQU $ff40
DEF rSTAT EQU $ff41
DEF rSCX  EQU $ff43
DEF rLY   EQU $ff44
DEF rLYC  EQU $ff45
DEF rBGP  EQU $ff47
DEF rWY   EQU $ff4a
DEF rWX   EQU $ff4b
DEF rIE   EQU $ffff
IF REFERENCE == 0
    DEF FIRST EQU 172
ELSE
    DEF FIRST EQU 55
ENDC
DEF SAMPLES EQU 16
DEF RESULT EQU $c000
DEF DONE EQU $c100

IF REFERENCE != 0
SECTION "STAT vector", ROM0[$48]
    ; Resume the sample with IME off so the Mode 0 request stays in IF.
    ret
ENDC

SECTION "Header", ROM0[$100]
    nop
    jp Start
    ds $150 - @, 0

SECTION "Probe", ROM0[$150]
Start:
    di
    ld sp, $dfff
    xor a
    ld [rIE], a
    ld [DONE], a
    call StopLcd
    ld a, $ff
    ldh [rLYC], a
    xor a
    ldh [rWY], a

    ld hl, RESULT
    ld e, 0
.row:
    ld d, 7
    call MeasureWx
    ld d, 0
    call MeasureWx
    inc e
    ld a, e
    cp 8
    jr nz, .row

    call StopLcd
    call Display
    ld a, $a5
    ld [DONE], a
.forever:
    jr .forever

MeasureWx:
    ld c, LOW(rSTAT)
    call Sweep
    ld [hli], a
    ld c, LOW(rIF)
    call Sweep
    ld [hli], a
    ret

; Count from LCD enable or the first opcode fetch at the STAT vector.
; FD means unbracketed on the early side, FE means the signal went low
; again, and FF means it was never seen. Use one register read per run so
; STAT and IF are observed at the same phase.
Sweep:
    push hl
    ld b, SAMPLES - 1
    ld h, $ff
.sample:
    push hl
    call Sample
    pop hl
    bit 1, a
    jr z, .inactive
    ld a, h
    cp $ff
    jr nz, .next
    ld a, FIRST + SAMPLES - 1
    sub b
    ld h, a
    jr .next
.inactive:
    ld a, h
    cp $ff
    jr z, .next
    ld h, $fe
.next:
    dec b
    bit 7, b
    jr z, .sample
    ld a, h
    cp FIRST
    jr nz, .return
    ld a, $fd
.return:
    pop hl
    ret

Sample:
    call StopLcd
    xor a
    ldh [rSTAT], a
    ld a, d
    ldh [rWX], a
    ld a, e
    ldh [rSCX], a
    ld hl, .delay
    ld a, l
    add b
    ld l, a
    jr nc, .enable
    inc h
.enable:
    ld a, $b1
    ldh [rLCDC], a
IF REFERENCE != 0
    ; Arm during line 0 Mode 3 so neither the STAT-write pulse nor a
    ; Mode 2 IRQ on line 0 can dispatch the handler.
    IF REFERENCE == 2
    call WaitVblank
    ENDC
.transfer:
    ldh a, [rSTAT]
    and 3
    cp 3
    jr nz, .transfer
    ld a, $20
    ldh [rSTAT], a
    xor a
    ldh [rIF], a
    ld a, 2
    ld [rIE], a
    ei
    halt
ENDC
    ; Enable only the Mode 0 source during line 1 Mode 3. Clearing IF
    ; here removes all requests from line 0 and the DMG STAT-write pulse.
    REPT FIRST - 12 - 3 * (REFERENCE != 0)
        nop
    ENDR
    ld a, 8
    ldh [rSTAT], a
    xor a
    ldh [rIF], a
    jp hl
.delay:
    REPT SAMPLES - 1
        nop
    ENDR
    ldh a, [c]
    ; Convert STAT Mode 3/0 to the same inactive/active bit as IF.
    bit 6, c
    ret z
    xor 2
    ret

StopLcd:
    ldh a, [rLCDC]
    bit 7, a
    ret z
    call WaitVblank
    xor a
    ldh [rLCDC], a
    ret

WaitVblank:
.wait:
    ldh a, [rLY]
    cp 144
    jr nz, .wait
    ret

Display:
    ld hl, $9800
    ld bc, $0400
.clear:
    xor a
    ld [hli], a
    dec bc
    ld a, b
    or c
    jr nz, .clear

    ld hl, Digits
    ld de, $8000
    ld b, 17 * 8
.copy:
    ld a, [hli]
    ld [de], a
    inc de
    ld [de], a
    inc de
    dec b
    jr nz, .copy

    ; Label the timing reference above the rows for flash-cart captures.
    ld a, REFERENCE + 1
    ld [$9801], a
    ; Space the eight rows and four result columns, with SCX at left.
    ld hl, $9821
    ld de, RESULT
    ld b, 0
.print:
    ld a, b
    inc a
    ld [hli], a
    inc hl
    inc hl
    ld c, 4
.column:
    ld a, [de]
    swap a
    call PrintNibble
    ld a, [de]
    inc de
    call PrintNibble
    inc hl
    dec c
    jr nz, .column
    ld a, l
    add 64 - 15
    ld l, a
    jr nc, .next
    inc h
.next:
    inc b
    ld a, b
    cp 8
    jr nz, .print
    ld a, $e4
    ldh [rBGP], a
    xor a
    ldh [rSCX], a
    ldh [$ff42], a
    ld a, $91
    ldh [rLCDC], a
    ret

PrintNibble:
    and $0f
    inc a
    ld [hli], a
    ret

; Blank tile followed by hexadecimal glyphs.
Digits:
    ds 8, 0
    db 0,$38,$44,$44,$44,$38,0,0
    db 0,$10,$30,$10,$10,$38,0,0
    db 0,$38,$04,$38,$40,$7c,0,0
    db 0,$78,$04,$38,$04,$78,0,0
    db 0,$44,$44,$7c,$04,$04,0,0
    db 0,$7c,$40,$78,$04,$78,0,0
    db 0,$38,$40,$78,$44,$38,0,0
    db 0,$7c,$04,$08,$10,$10,0,0
    db 0,$38,$44,$38,$44,$38,0,0
    db 0,$38,$44,$3c,$04,$38,0,0
    db 0,$38,$44,$7c,$44,$44,0,0
    db 0,$78,$44,$78,$44,$78,0,0
    db 0,$3c,$40,$40,$40,$3c,0,0
    db 0,$78,$44,$44,$44,$78,0,0
    db 0,$7c,$40,$78,$40,$7c,0,0
    db 0,$7c,$40,$78,$40,$40,0,0
