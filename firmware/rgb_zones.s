! RGB+ 1.5 extension for the SC3's 12 RGB positions and Line In routing.
! Addresses and call sites are specific to the v2.5.2 image with CBTN v4.
! See docs/rgb-zones.md for the register and memory layout.
	.equ ZONE_MODE, 13
	.equ MODE_GP, -32364
	.equ PALETTE_GP, -40432
	.equ FRAME_GP, -40468
	.equ RESPONSE_PTR_GP, -38796
	.equ ZONE_BYTES, 36
	.equ ROUTE_GP, PALETTE_GP+ZONE_BYTES-1
	.equ ROUTE_SLOT, 0x20
	.equ LINE_GAIN_GP, -24836

	.section .zone_code, "ax", @progbits
	.global zone_command, zone_frame, zone_init
	ret5	$lp			! guard the old routine entry

zone_command:
	bnec	$r1, #ZONE_BYTES+1, .Llegacy
	lbi333	$r2, [$r0 + #0]
	bnec	$r2, #5, .Lreject
	lbi	$r2, [$r0 + #ZONE_BYTES+1]
	bnec	$r2, #0x16, .Lreject
	mfsr	$r5, $psw
	setgie.d
	dsb
	addi.gp	$r3, #PALETTE_GP
	movi	$r4, #6554
	addi45	$r0, #1
	movi55	$r1, #0
.Lnormalize:
	subi333	$r2, $r1, #6
	slti45	$r2, #3			! position 2 uses the stock divisor 5
	lbi.bi	$r2, [$r0], #1
	beqzs8	.Lscale
	slli333	$r2, $r2, #1
.Lscale:
	mul33	$r2, $r4
	srli45	$r2, #16		! floor(x / 10), exact for 0..510
	bnec	$r1, #ZONE_BYTES-1, .Lstore
	lbi.gp	$r4, [+#ROUTE_GP]
	andi	$r4, $r4, #0xc0
	or33	$r2, $r4		! top two bits of the last palette byte hold Line In mode
.Lstore:
	sb	$r2, [$r3 + ($r1 << #0)]
	addi45	$r1, #1
	bnec	$r1, #ZONE_BYTES, .Lnormalize
	movi55	$r2, #ZONE_MODE
	sbi.gp	$r2, [+#MODE_GP]
	mtsr	$r5, $psw
	isb
.Lreject:
	ret5	$lp

.Llegacy:
	beqc	$r1, #4, .Lsingle_color
	j	line_command
.Lsingle_color:
	j	rgb_plus_color_command

zone_frame:
	lbi.gp	$r0, [+#MODE_GP]
	bnec	$r0, #ZONE_MODE, .Lold_frame
	mfsr	$r5, $psw
	setgie.d
	dsb
	addi.gp	$r0, #FRAME_GP
	addi.gp	$r1, #PALETTE_GP
	movi55	$r3, #9
.Lcopy:
	lwi333.bi $r2, [$r1], #4
	swi333.bi $r2, [$r0], #4
	subi45	$r3, #1
	bnez38	$r3, .Lcopy
	lbi	$r2, [$r0 + #-1]
	andi	$r2, $r2, #0x3f
	sbi	$r2, [$r0 + #-1]		! strip Line In state from the PWM frame
	mtsr	$r5, $psw
	isb
	j	rgb_apply_overlays
.Lold_frame:
	j	rgb_plus_frame

zone_init:
	sethi	$r2, #0x133
	ori	$r2, $r2, #0xe48		! ROM source of the old RAM initialization table
	j	rgb_send

	.section .line_code, "ax", @progbits
! Unreferenced application flash-range helper; fail if its old entry is called.
	movi	$r0, #-247
	ret5	$lp

line_command:
	lbi333	$r2, [$r0 + #0]
	beqc	$r1, #2, .Lset_route
	bnec	$r1, #1, .Lother_command
	bnec	$r2, #2, .Lother_command
	lwi.gp	$r3, [+#RESPONSE_PTR_GP]
	sethi	$r2, #0x32315
	ori	$r2, $r2, #0xa52		! "RZ12", little-endian data
	swi333	$r2, [$r3 + #0x1c]
	sethi	$r2, #0x314e4
	ori	$r2, $r2, #0x94c		! "LIN1", followed by the applied mode
	swi	$r2, [$r3 + #0x20]
	lbi.gp	$r2, [+#ROUTE_GP]
	srli45	$r2, #6
	sbi	$r2, [$r3 + #0x24]
.Lother_command:
	j	rgb_plus_other_commands
.Lset_route:
	bnec	$r2, #6, .Lother_command
	lbi333	$r2, [$r0 + #2]
	bnec	$r2, #0x16, .Lreturn
	lbi333	$r2, [$r0 + #1]
	slti45	$r2, #3
	beqzs8	.Lreturn
	slli333	$r2, $r2, #6
	lbi.gp	$r3, [+#ROUTE_GP]
	andi	$r3, $r3, #0x3f
	or33	$r2, $r3
	sbi.gp	$r2, [+#ROUTE_GP]		! one-byte store; RGB writes use this same USB dispatcher
.Lreturn:
	ret5	$lp

line_gain:
	lwi37.sp $r0, [+#ROUTE_SLOT]
	beqz38	$r0, .Llegacy_gain
	! Stock mono/stereo gain caches the channel count. In exclusive modes pass
	! the raw stereo line buffer to the output mix with the stock Q12 gain.
	bnez	$r9, .Lmic_present
	j	stock_no_line		! no mic buffer: don't enter the mic effects
.Lmic_present:
	j	stock_mic_processing
.Llegacy_gain:
	addi.gp	$r0, #-24844
	j	stock_line_gain

line_usb_mix:
	lwi37.sp $r4, [+#ROUTE_SLOT]
	andi	$r0, $r4, #1
	beqz38	$r0, .Lusb_done
	subi45	$r4, #1
	mov55	$r5, $r11
	jal	line_mix_fader
.Lusb_done:
	addi.gp	$r0, #-24796
	j	stock_usb_output

! Saturating stereo add, with Q12 gain on r4 (source) before adding to r5.
! Origin of the split points: dank0i/sc3, docs/routing-patch.md.
line_mix:
	slli333	$r1, $r6, #1
	beqz38	$r1, .Lmix_done
	movi55	$r0, #0
.Lmix_sample:
	lhs	$r2, [$r4 + ($r0 << #1)]
	lhs	$r3, [$r5 + ($r0 << #1)]
	mul	$r2, $r16, $r2
	addi	$r2, $r2, #0x800
	srai45	$r2, #12
	add45	$r2, $r3
	clips	$r2, $r2, #0xf
	sh	$r2, [$r5 + ($r0 << #1)]
	addi45	$r0, #1
	slts45	$r0, $r1
	bnezs8	.Lmix_sample
.Lmix_done:
	ret5	$lp

	.section .line_audio, "ax", @progbits
! Replace the unrolled unity sum with the shared loop; keep the original
! no-mic alias in Both mode. The remainder of this block holds the frame hook.
	bnez	$r9, .Llegacy_sum
	mov55	$r9, $fp
	j	stock_line_setup
.Llegacy_sum:
	mov55	$r4, $fp
	mov55	$r5, $r9
	movi	$r16, #4096
	jal	line_mix
	j	stock_line_setup
.Loriginal_routing:
	j	stock_line_routing

line_frame:
	movi55	$r0, #0
	swi37.sp $r0, [+#ROUTE_SLOT]
	bnez	$fp, .Lline_present
	j	stock_no_line
.Lline_present:
	lbi.gp	$r0, [+#ROUTE_GP]
	srli45	$r0, #6
	beqz38	$r0, .Loriginal_routing
	subi45	$r0, #1
	or	$r0, $fp, $r0		! halfword-aligned PCM pointer; low bit marks USB
	swi37.sp $r0, [+#ROUTE_SLOT]
	nop16				! fall through to stock_line_setup

	.section .line_dac, "ax", @progbits
! Compact the existing stereo add at the end of the headphone mix. The
! no-aux branch still lands on the original hook at stock_dac_add_line.
	lwi450	$r4, [$sp]
	mov55	$r5, $r10
	movi	$r16, #4096
	jal	line_mix
line_dac_mix:
	lwi37.sp $r4, [+#ROUTE_SLOT]
	beqz38	$r4, .Ldac_done
	andi	$r0, $r4, #1
	bnez38	$r0, .Ldac_done
	mov55	$r5, $r10
	jal	line_mix_fader
.Ldac_done:
	addi.gp	$r0, #-27100
	j	stock_dac_output

line_mix_fader:
	lwi.gp	$r16, [+#LINE_GAIN_GP]
	j	line_mix

	.section .hook_usb, "ax", @progbits
	j	zone_command
	.section .hook_init, "ax", @progbits
	jal	zone_init
	.section .hook_frame, "ax", @progbits
	jal	zone_frame
	.section .hook_audio_start, "ax", @progbits
	j	line_frame
	.section .hook_line_gain, "ax", @progbits
	j	line_gain
	.section .hook_dac_mix, "ax", @progbits
	j	line_dac_mix
	.section .hook_usb_mix, "ax", @progbits
	j	line_usb_mix
