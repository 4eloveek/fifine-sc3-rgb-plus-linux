rgb_plus_color_command = 0x1ec78;
rgb_plus_other_commands = 0x1ec98;
rgb_plus_frame = 0x1ecc2;
rgb_apply_overlays = 0x2ee90;
rgb_send = 0x2ea2c;

SECTIONS
{
    .zone_code  0x11e66 : SUBALIGN(2) { *(.zone_code) }
    .hook_usb   0x1ec74 : SUBALIGN(2) { *(.hook_usb) }
    .hook_init  0x2eada : SUBALIGN(2) { *(.hook_init) }
    .hook_frame 0x2ec7c : SUBALIGN(2) { *(.hook_frame) }
    /DISCARD/ : { *(*) }
}

ASSERT(ADDR(.zone_code) == 0x11e66 && SIZEOF(.zone_code) <= 190, "RGB code exceeds its host routine")
ASSERT(SIZEOF(.hook_usb) == 4 && SIZEOF(.hook_init) == 4 && SIZEOF(.hook_frame) == 4, "RGB hook size mismatch")
