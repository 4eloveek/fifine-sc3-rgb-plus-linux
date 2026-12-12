! Experimental repair for the verified RGB Zones + Line In image.
! Replaces 0x3f110..0x3f148, the sender called by CBTN at 0xc8ef2.
! Source protocol/image: wopln/FIFINE-SC3-RGB-Plus v2.5.2 (MIT).
! See docs/cbtn-windows.md. No USB operation is performed by this source.
!
! Keep original TXCSR values on every endpoint except MI_03 / endpoint 1.
! Endpoint 1 is interrupt IN: preserve its DATA toggle and clear ISO.

    .text
    .global cbtn_usb_send
cbtn_usb_send:
    push25  $r6, #0
    fexti33 $r0, #3
    sethi   $r3, #0x40000
    sbi     $r0, [$r3 + #0x30e]
    slti    $r15, $r2, #0xc1
    bnezs8  .Lbounded
    movi    $r2, #0xc0
.Lbounded:
    movi    $r6, #0x6048
    bnec    $r0, #1, .Lprepare
    movi    $r6, #0x2008
.Lprepare:
    shi     $r6, [$r3 + #0x312]
    jal     0x3f298
    subi45  $r6, #7
    sethi   $r3, #0x40000
    shi     $r6, [$r3 + #0x312]
    movi55  $r0, #0
    pop25   $r6, #0
