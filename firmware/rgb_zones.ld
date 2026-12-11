rgb_plus_color_command = 0x1ec78;
rgb_plus_other_commands = 0x1ec98;
rgb_plus_frame = 0x1ecc2;
rgb_apply_overlays = 0x2ee90;
rgb_send = 0x2ea2c;
stock_no_line = 0x1c526;
stock_line_routing = 0x1c21c;
stock_line_setup = 0x1c2de;
stock_line_gain = 0x1c306;
stock_mic_processing = 0x1c314;
stock_dac_output = 0x1cb0c;
stock_usb_output = 0x1ce40;

SECTIONS
{
    .line_code  0x113b6 : SUBALIGN(2) { *(.line_code) }
    .zone_code  0x11e66 : SUBALIGN(2) { *(.zone_code) }
    .hook_audio_start 0x1c218 : SUBALIGN(2) { *(.hook_audio_start) }
    .line_audio 0x1c2a2 : SUBALIGN(2) { *(.line_audio) }
    .hook_line_gain 0x1c302 : SUBALIGN(2) { *(.hook_line_gain) }
    .line_dac   0x1cad2 : SUBALIGN(2) { *(.line_dac) }
    .hook_dac_mix 0x1cb08 : SUBALIGN(2) { *(.hook_dac_mix) }
    .hook_usb_mix 0x1ce3c : SUBALIGN(2) { *(.hook_usb_mix) }
    .hook_usb   0x1ec74 : SUBALIGN(2) { *(.hook_usb) }
    .hook_init  0x2eada : SUBALIGN(2) { *(.hook_init) }
    .hook_frame 0x2ec7c : SUBALIGN(2) { *(.hook_frame) }
    /DISCARD/ : { *(*) }
}

ASSERT(ADDR(.zone_code) == 0x11e66 && SIZEOF(.zone_code) <= 190, "RGB code exceeds its host routine")
ASSERT(SIZEOF(.hook_usb) == 4 && SIZEOF(.hook_init) == 4 && SIZEOF(.hook_frame) == 4, "RGB hook size mismatch")
ASSERT(SIZEOF(.line_code) <= 186, "Line In code exceeds the unused routine")
ASSERT(ADDR(.line_audio) + SIZEOF(.line_audio) == stock_line_setup, "Line In frame hook must end at the gain setup")
ASSERT(ADDR(.line_dac) + SIZEOF(.line_dac) <= 0x1cb08, "Line In code exceeds the headphone mix block")
ASSERT(SIZEOF(.hook_audio_start) == 4 && SIZEOF(.hook_line_gain) == 4 && SIZEOF(.hook_dac_mix) == 4 && SIZEOF(.hook_usb_mix) == 4, "Line In hook size mismatch")
