! Experimental RGB+ 1.5 extension for the SC3's 12 RGB positions.
! Addresses and call sites are specific to the v2.5.2 image with CBTN v4.
! See docs/rgb-zones.md for the register and memory layout.
	.equ ZONE_MODE, 13
	.equ MODE_GP, -32364
	.equ PALETTE_GP, -40432
	.equ FRAME_GP, -40468
	.equ RESPONSE_PTR_GP, -38796
	.equ ZONE_BYTES, 36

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
	bnec	$r1, #1, .Lrest
	lbi333	$r2, [$r0 + #0]
	bnec	$r2, #2, .Lrest
	lwi.gp	$r3, [+#RESPONSE_PTR_GP]
	sethi	$r2, #0x32315
	ori	$r2, $r2, #0xa52		! "RZ12", little-endian data
	swi333	$r2, [$r3 + #0x1c]
.Lrest:
	j	rgb_plus_other_commands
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
	mtsr	$r5, $psw
	isb
	j	rgb_apply_overlays
.Lold_frame:
	j	rgb_plus_frame

zone_init:
	sethi	$r2, #0x133
	ori	$r2, $r2, #0xe48		! ROM source of the old RAM initialization table
	j	rgb_send

	.section .hook_usb, "ax", @progbits
	j	zone_command
	.section .hook_init, "ax", @progbits
	jal	zone_init
	.section .hook_frame, "ax", @progbits
	jal	zone_frame
