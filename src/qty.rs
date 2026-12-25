//! Quantity «x N» read straight from the game pixels. Windows OCR mangles the
//! small gray digits of this pixel font; at native size the glyphs are stable,
//! so each one is matched against grayscale templates harvested from real
//! trade screenshots.

use crate::geom::{Rect, RgbImage};

const GW: usize = 6;
const GH: usize = 9;
const CELLS: usize = GW * GH;

/// 6×9 ink maps (0..255) of the trade-list digit font, cut from real trade
/// screenshots; matched nearest-neighbour. 5 and 9 are synthesized from the
/// strokes of 6/3 and a header «9» since no list sample had them.
const BANK: &[(char, [u8; CELLS])] = &[
    ('0', [64, 214, 230, 230, 196, 43, 175, 48, 0, 0, 55, 84, 191, 0, 0, 0, 0, 182, 191, 0, 0, 0, 0, 191, 191, 0, 0, 0, 0, 191, 191, 0, 0, 0, 0, 191, 191, 0, 0, 0, 0, 173, 138, 102, 0, 0, 102, 84, 13, 78, 196, 205, 93, 6]),
    ('0', [79, 235, 230, 230, 206, 46, 217, 52, 0, 0, 92, 73, 191, 0, 0, 0, 28, 167, 189, 0, 0, 0, 8, 195, 185, 0, 0, 0, 4, 193, 189, 0, 0, 0, 12, 197, 191, 0, 0, 0, 40, 180, 186, 87, 4, 14, 136, 85, 19, 89, 211, 219, 106, 6]),
    ('0', [9, 175, 229, 229, 236, 90, 85, 195, 0, 0, 70, 160, 94, 85, 0, 0, 19, 189, 119, 85, 0, 0, 3, 173, 128, 85, 0, 0, 0, 170, 113, 85, 0, 0, 6, 176, 90, 85, 0, 0, 26, 196, 69, 205, 33, 21, 121, 129, 7, 57, 222, 232, 179, 23]),
    ('0', [81, 238, 230, 230, 229, 61, 226, 70, 0, 0, 112, 122, 191, 0, 0, 0, 42, 212, 191, 0, 0, 0, 18, 200, 191, 0, 0, 0, 13, 198, 191, 0, 0, 0, 23, 203, 191, 0, 0, 0, 55, 219, 231, 125, 24, 37, 153, 99, 40, 158, 231, 234, 142, 12]),
    ('0', [35, 118, 132, 124, 124, 27, 90, 21, 0, 0, 5, 17, 125, 0, 0, 0, 0, 71, 110, 0, 0, 0, 0, 108, 101, 0, 0, 0, 0, 104, 109, 0, 0, 0, 0, 108, 112, 0, 0, 0, 2, 99, 80, 25, 0, 0, 36, 77, 17, 12, 89, 114, 70, 17]),
    ('0', [49, 130, 133, 129, 117, 25, 102, 20, 0, 0, 17, 17, 105, 0, 0, 0, 2, 60, 69, 0, 0, 0, 0, 127, 62, 0, 0, 0, 0, 134, 72, 0, 0, 0, 0, 128, 103, 0, 0, 0, 4, 100, 98, 16, 0, 0, 46, 74, 22, 18, 101, 115, 66, 17]),
    ('1', [0, 10, 19, 224, 237, 249, 31, 115, 199, 147, 173, 200, 119, 138, 157, 0, 109, 217, 20, 10, 0, 0, 123, 247, 0, 0, 0, 0, 123, 247, 0, 0, 0, 0, 123, 247, 0, 0, 0, 0, 123, 246, 0, 0, 0, 0, 123, 246, 0, 0, 0, 0, 119, 238]),
    ('1', [0, 20, 163, 255, 220, 81, 44, 213, 221, 221, 204, 0, 181, 179, 71, 102, 204, 0, 51, 10, 0, 102, 204, 0, 0, 0, 0, 102, 204, 0, 0, 0, 0, 102, 204, 0, 0, 0, 0, 102, 204, 0, 0, 0, 0, 102, 204, 0, 0, 0, 0, 102, 204, 0]),
    ('2', [36, 222, 229, 229, 230, 132, 97, 148, 0, 0, 0, 213, 120, 15, 0, 0, 0, 193, 21, 0, 0, 0, 0, 205, 2, 38, 113, 128, 128, 175, 40, 139, 91, 102, 102, 52, 131, 61, 0, 0, 0, 0, 164, 2, 0, 0, 0, 0, 208, 186, 201, 206, 206, 206]),
    ('2', [76, 230, 229, 229, 222, 42, 219, 0, 0, 0, 40, 135, 158, 0, 0, 0, 10, 204, 9, 0, 0, 0, 48, 204, 11, 89, 118, 128, 170, 110, 154, 138, 95, 102, 94, 13, 225, 33, 0, 0, 0, 0, 219, 0, 0, 0, 0, 0, 198, 148, 179, 180, 181, 197]),
    ('2', [65, 231, 230, 230, 201, 43, 145, 109, 0, 0, 125, 62, 142, 24, 0, 0, 115, 66, 37, 0, 0, 0, 122, 78, 8, 74, 125, 128, 171, 53, 80, 149, 106, 102, 85, 17, 171, 82, 3, 0, 0, 0, 164, 17, 23, 29, 29, 7, 224, 217, 230, 233, 233, 133]),
    ('2', [90, 230, 229, 229, 239, 51, 219, 0, 0, 0, 85, 194, 166, 0, 0, 0, 24, 223, 26, 0, 0, 0, 67, 231, 15, 110, 128, 128, 195, 139, 160, 174, 102, 102, 102, 15, 227, 43, 0, 0, 0, 0, 219, 4, 14, 15, 15, 15, 247, 209, 231, 231, 231, 231]),
    ('2', [17, 99, 141, 124, 130, 69, 50, 55, 0, 0, 0, 90, 53, 9, 0, 0, 0, 75, 0, 0, 0, 0, 0, 101, 0, 6, 44, 74, 86, 138, 25, 82, 37, 37, 43, 33, 63, 44, 0, 0, 0, 0, 77, 0, 0, 0, 0, 0, 96, 53, 72, 82, 81, 89]),
    ('3', [28, 192, 229, 229, 230, 107, 75, 156, 0, 0, 0, 212, 98, 50, 0, 0, 0, 196, 0, 0, 39, 86, 96, 183, 0, 0, 48, 108, 120, 175, 37, 0, 0, 0, 0, 151, 129, 0, 0, 0, 0, 121, 101, 131, 0, 0, 0, 200, 11, 74, 181, 220, 189, 47]),
    ('3', [17, 151, 211, 186, 204, 98, 36, 130, 0, 0, 0, 199, 40, 30, 0, 0, 0, 133, 0, 0, 30, 66, 72, 139, 0, 0, 38, 83, 91, 164, 22, 0, 0, 0, 0, 116, 84, 0, 0, 0, 0, 70, 45, 103, 0, 0, 0, 189, 3, 37, 120, 168, 144, 41]),
    ('3', [30, 174, 230, 230, 213, 49, 69, 126, 0, 0, 88, 53, 64, 85, 0, 0, 74, 69, 0, 0, 63, 92, 150, 54, 0, 0, 84, 115, 185, 62, 16, 32, 4, 0, 58, 96, 92, 77, 0, 0, 30, 150, 78, 120, 0, 3, 114, 144, 7, 72, 199, 225, 172, 41]),
    ('3', [49, 233, 229, 229, 230, 55, 185, 91, 0, 0, 0, 219, 144, 0, 0, 0, 0, 219, 0, 0, 37, 87, 98, 151, 0, 0, 46, 109, 123, 134, 48, 0, 0, 0, 0, 219, 177, 0, 0, 0, 0, 219, 201, 16, 0, 0, 26, 224, 31, 113, 203, 222, 183, 46]),
    ('4', [0, 0, 0, 32, 181, 195, 0, 0, 22, 138, 64, 115, 0, 18, 125, 88, 1, 143, 6, 90, 143, 23, 15, 147, 26, 158, 58, 0, 29, 150, 147, 77, 19, 45, 50, 151, 157, 22, 55, 66, 62, 205, 26, 6, 13, 12, 12, 151, 0, 0, 0, 0, 24, 154]),
    ('4', [0, 0, 0, 15, 179, 253, 0, 0, 16, 155, 131, 231, 0, 8, 103, 166, 39, 219, 1, 47, 155, 66, 0, 219, 19, 134, 78, 0, 0, 219, 109, 169, 27, 67, 77, 229, 141, 95, 57, 96, 101, 233, 27, 14, 13, 18, 18, 221, 0, 0, 0, 0, 0, 207]),
    // Open-top «4» from ultrawide gift rows (482).
    ('4', [0, 0, 0, 132, 238, 34, 0, 0, 29, 182, 137, 9, 0, 0, 193, 61, 123, 17, 0, 77, 153, 0, 174, 18, 26, 205, 4, 0, 175, 18, 153, 100, 0, 0, 175, 18, 177, 250, 255, 255, 255, 250, 0, 0, 0, 0, 118, 6, 0, 0, 0, 0, 176, 19]),
    ('4', [0, 0, 0, 71, 165, 16, 0, 0, 26, 197, 148, 8, 0, 0, 153, 92, 115, 13, 0, 51, 158, 0, 158, 13, 15, 219, 28, 0, 164, 13, 111, 102, 0, 0, 165, 13, 172, 207, 229, 240, 240, 206, 0, 0, 0, 0, 103, 1, 0, 0, 0, 0, 166, 14]),
    // Gift-list «1» (11 / 21 / 215) — stem + top flag, no crossbar.
    ('1', [0, 3, 34, 91, 132, 67, 1, 70, 131, 147, 106, 24, 88, 119, 67, 18, 3, 0, 43, 22, 7, 37, 75, 0, 0, 0, 0, 54, 107, 0, 0, 0, 0, 54, 107, 0, 0, 0, 0, 54, 107, 0, 0, 0, 0, 54, 107, 0, 0, 0, 0, 43, 86, 0]),
    ('1', [0, 11, 21, 112, 125, 139, 38, 93, 147, 124, 156, 188, 149, 121, 92, 0, 83, 165, 51, 25, 0, 0, 94, 188, 0, 0, 0, 0, 98, 196, 0, 0, 0, 0, 98, 197, 0, 0, 0, 0, 98, 197, 0, 0, 0, 0, 98, 197, 0, 0, 0, 0, 76, 151]),
    ('1', [0, 12, 73, 159, 206, 110, 20, 120, 162, 177, 155, 49, 145, 144, 66, 53, 95, 36, 60, 23, 5, 71, 150, 43, 0, 0, 0, 79, 166, 43, 0, 0, 0, 79, 166, 42, 0, 0, 0, 79, 165, 40, 0, 0, 0, 79, 165, 40, 0, 0, 0, 52, 106, 7]),
    ('5', [31, 173, 209, 207, 210, 143, 87, 115, 1, 0, 15, 131, 117, 55, 1, 2, 9, 75, 138, 111, 89, 91, 92, 42, 152, 145, 110, 105, 124, 130, 32, 6, 1, 0, 12, 147, 122, 15, 0, 0, 6, 136, 105, 100, 0, 1, 28, 191, 13, 74, 177, 211, 175, 44]),
    // Real gift-list «5» harvested from Discord ultrawide gift trades.
    ('5', [100, 144, 130, 130, 130, 64, 109, 37, 0, 0, 0, 0, 92, 2, 30, 44, 16, 0, 124, 99, 69, 40, 119, 46, 43, 12, 7, 2, 31, 51, 7, 0, 0, 0, 33, 72, 71, 8, 0, 0, 37, 64, 108, 46, 6, 16, 107, 56, 26, 38, 90, 123, 72, 10]),
    ('5', [43, 170, 206, 203, 179, 42, 136, 75, 0, 0, 45, 51, 161, 0, 0, 0, 17, 8, 187, 26, 71, 73, 44, 6, 212, 73, 89, 92, 118, 38, 208, 33, 0, 0, 74, 38, 191, 0, 0, 0, 54, 47, 173, 0, 0, 0, 74, 45, 140, 113, 69, 94, 189, 62]),
    ('5', [211, 188, 188, 188, 188, 187, 219, 0, 0, 0, 0, 0, 219, 2, 31, 65, 47, 6, 238, 130, 117, 114, 155, 177, 140, 16, 13, 10, 16, 219, 15, 0, 0, 0, 0, 200, 129, 0, 0, 0, 0, 206, 226, 43, 22, 32, 87, 234, 67, 119, 139, 156, 139, 59]),
    // Bright gift-list «5» (Обычный подарок x 5) from Discord ultrawide trade.
    ('5', [137, 212, 185, 185, 185, 156, 129, 62, 6, 6, 6, 6, 129, 55, 25, 47, 20, 0, 131, 131, 148, 159, 174, 96, 85, 58, 0, 0, 23, 206, 0, 0, 0, 0, 0, 206, 78, 20, 0, 0, 0, 198, 150, 28, 0, 0, 8, 214, 77, 180, 135, 136, 197, 125]),
    ('6', [36, 220, 229, 229, 230, 238, 104, 139, 0, 0, 0, 146, 171, 4, 2, 4, 1, 96, 206, 80, 100, 98, 101, 84, 222, 135, 121, 112, 123, 214, 207, 28, 0, 0, 0, 191, 184, 0, 0, 0, 0, 183, 124, 146, 0, 0, 40, 220, 23, 123, 191, 230, 202, 49]),
    ('6', [12, 138, 230, 230, 229, 112, 64, 128, 0, 0, 0, 158, 65, 126, 0, 1, 0, 62, 73, 175, 95, 88, 99, 25, 80, 191, 119, 106, 124, 97, 78, 124, 0, 0, 0, 167, 67, 126, 0, 0, 0, 191, 64, 128, 0, 0, 91, 187, 6, 62, 177, 222, 165, 45]),
    ('6', [30, 199, 229, 229, 230, 240, 86, 148, 0, 0, 0, 112, 148, 10, 0, 0, 0, 75, 170, 72, 95, 86, 97, 87, 191, 147, 119, 107, 122, 205, 176, 46, 0, 0, 0, 152, 146, 0, 0, 0, 0, 138, 72, 146, 0, 0, 2, 204, 13, 98, 189, 230, 192, 47]),
    ('6', [46, 235, 229, 229, 230, 207, 158, 111, 0, 0, 0, 201, 208, 0, 0, 0, 0, 91, 232, 94, 95, 88, 99, 60, 235, 118, 118, 109, 123, 184, 219, 0, 0, 0, 0, 212, 217, 0, 0, 0, 0, 215, 169, 122, 0, 0, 35, 226, 30, 139, 206, 230, 191, 47]),
    ('6', [12, 60, 82, 75, 78, 62, 41, 52, 0, 0, 0, 29, 53, 10, 0, 0, 0, 30, 61, 8, 23, 25, 31, 18, 77, 18, 47, 50, 63, 69, 74, 1, 0, 0, 0, 61, 52, 0, 0, 0, 0, 62, 49, 26, 0, 0, 0, 102, 18, 22, 39, 87, 73, 50]),
    ('6', [39, 123, 114, 94, 106, 111, 69, 41, 0, 0, 0, 21, 67, 1, 0, 2, 0, 11, 76, 14, 32, 57, 61, 41, 91, 34, 26, 11, 32, 80, 77, 3, 0, 0, 0, 59, 60, 4, 0, 0, 0, 81, 51, 45, 0, 25, 30, 122, 11, 18, 26, 69, 49, 34]),
    ('6', [17, 149, 230, 230, 229, 136, 64, 134, 3, 0, 0, 181, 72, 128, 1, 6, 0, 98, 95, 179, 105, 113, 102, 25, 101, 191, 128, 128, 132, 130, 100, 128, 0, 0, 3, 193, 80, 128, 0, 0, 7, 195, 65, 144, 8, 4, 112, 242, 6, 110, 221, 230, 212, 67]),
    ('6', [64, 232, 230, 230, 240, 65, 128, 109, 0, 0, 99, 86, 178, 28, 0, 0, 60, 77, 206, 104, 102, 102, 102, 25, 241, 174, 128, 128, 191, 64, 212, 54, 0, 0, 109, 81, 168, 9, 0, 0, 104, 97, 113, 103, 0, 6, 136, 71, 34, 172, 228, 229, 127, 6]),
    ('7', [220, 230, 229, 229, 230, 250, 0, 0, 0, 0, 12, 205, 0, 0, 0, 0, 98, 162, 0, 0, 0, 43, 181, 32, 0, 0, 0, 127, 126, 13, 0, 0, 66, 151, 43, 0, 0, 11, 132, 123, 7, 0, 0, 62, 145, 22, 0, 0, 13, 132, 137, 0, 0, 0]),
    ('7', [126, 123, 122, 122, 122, 155, 0, 0, 0, 0, 0, 107, 0, 0, 0, 4, 66, 49, 0, 0, 0, 23, 63, 14, 0, 0, 0, 62, 26, 0, 0, 0, 44, 62, 0, 0, 0, 14, 100, 0, 0, 0, 0, 69, 52, 0, 0, 0, 19, 79, 20, 0, 0, 0]),
    ('8', [68, 238, 230, 230, 226, 56, 128, 107, 0, 0, 122, 61, 141, 58, 0, 0, 110, 55, 87, 132, 102, 102, 158, 53, 89, 173, 128, 128, 165, 51, 157, 54, 0, 0, 88, 90, 168, 2, 0, 0, 73, 121, 157, 102, 0, 7, 132, 76, 33, 139, 217, 228, 153, 21]),
    ('8', [32, 123, 138, 129, 135, 108, 71, 63, 0, 0, 0, 85, 74, 11, 0, 0, 0, 85, 41, 30, 33, 38, 43, 112, 41, 85, 65, 76, 85, 130, 89, 51, 0, 0, 0, 97, 85, 0, 0, 0, 0, 29, 83, 33, 0, 0, 5, 116, 22, 29, 74, 123, 115, 95]),
    // Ultrawide gift «8» (880 / 482 / 380) — bright waist between the two bowls.
    ('8', [18, 149, 222, 233, 156, 18, 146, 142, 7, 0, 128, 146, 156, 73, 0, 0, 71, 145, 146, 74, 0, 0, 91, 146, 36, 255, 255, 255, 255, 36, 169, 119, 0, 0, 65, 143, 206, 48, 0, 0, 36, 203, 176, 65, 0, 0, 56, 191, 87, 248, 236, 223, 255, 91]),
    ('8', [18, 145, 217, 235, 158, 18, 146, 143, 8, 1, 129, 146, 146, 73, 0, 0, 63, 145, 146, 81, 0, 0, 87, 146, 36, 255, 255, 255, 255, 36, 164, 124, 0, 0, 53, 154, 200, 57, 0, 0, 28, 216, 168, 70, 0, 0, 54, 193, 87, 246, 239, 222, 255, 91]),
    ('8', [35, 207, 255, 255, 209, 38, 152, 109, 0, 0, 83, 146, 173, 70, 0, 0, 73, 146, 146, 120, 6, 13, 141, 145, 64, 227, 212, 225, 236, 27, 188, 71, 0, 0, 59, 139, 195, 17, 0, 0, 42, 178, 173, 63, 0, 0, 93, 155, 60, 201, 255, 255, 221, 64]),
    ('8', [18, 150, 214, 215, 151, 18, 146, 138, 5, 0, 128, 146, 167, 67, 0, 0, 70, 144, 150, 73, 0, 0, 94, 146, 38, 255, 255, 255, 255, 36, 171, 102, 0, 0, 56, 137, 205, 13, 0, 0, 39, 165, 175, 50, 0, 0, 64, 152, 86, 237, 212, 211, 248, 89]),
    ('8', [18, 187, 253, 254, 204, 44, 146, 111, 0, 0, 56, 137, 146, 73, 0, 0, 47, 133, 126, 118, 2, 5, 126, 145, 43, 217, 184, 198, 227, 30, 161, 73, 0, 0, 36, 146, 168, 29, 0, 0, 18, 170, 152, 64, 0, 0, 64, 165, 40, 165, 249, 255, 212, 67]),
    ('8', [74, 242, 230, 230, 242, 64, 171, 117, 0, 0, 128, 68, 194, 85, 0, 0, 128, 80, 124, 160, 102, 102, 169, 59, 115, 187, 128, 128, 179, 58, 191, 68, 0, 0, 104, 121, 201, 19, 0, 0, 100, 174, 196, 105, 9, 29, 157, 112, 49, 186, 231, 233, 184, 35]),
    ('8', [71, 242, 230, 230, 236, 61, 143, 114, 0, 0, 125, 63, 159, 68, 0, 0, 118, 61, 101, 145, 102, 102, 161, 55, 96, 179, 128, 128, 169, 53, 172, 57, 0, 0, 93, 103, 188, 3, 0, 0, 80, 141, 170, 102, 0, 6, 132, 84, 38, 159, 224, 230, 163, 24]),
    ('9', [49, 192, 215, 202, 163, 33, 200, 37, 2, 1, 58, 137, 187, 9, 0, 0, 25, 169, 182, 9, 0, 0, 44, 182, 122, 104, 116, 119, 134, 194, 25, 80, 96, 96, 93, 183, 102, 5, 1, 0, 28, 168, 171, 8, 0, 0, 109, 131, 89, 164, 202, 201, 156, 31]),
    ('x', [255, 81, 15, 0, 51, 255, 73, 169, 77, 73, 160, 73, 0, 137, 103, 121, 173, 0, 0, 42, 111, 147, 114, 0, 0, 0, 153, 153, 0, 0, 0, 175, 109, 109, 175, 0, 85, 184, 83, 52, 126, 105, 170, 133, 50, 11, 59, 189, 224, 45, 0, 0, 41, 204]),
    ('x', [255, 51, 0, 33, 107, 203, 80, 126, 55, 82, 176, 58, 6, 154, 136, 118, 117, 0, 0, 137, 211, 142, 0, 0, 0, 59, 183, 153, 0, 0, 0, 183, 114, 96, 148, 0, 146, 117, 44, 81, 162, 0, 241, 48, 0, 55, 119, 46, 207, 41, 0, 0, 32, 161]),
    ('x', [255, 51, 0, 35, 120, 255, 88, 151, 67, 83, 180, 73, 12, 174, 140, 124, 138, 0, 0, 140, 201, 152, 44, 0, 0, 62, 184, 153, 0, 0, 0, 184, 114, 109, 175, 0, 146, 144, 57, 89, 184, 32, 253, 85, 17, 56, 131, 97, 249, 50, 0, 0, 39, 197]),
    ('x', [0, 255, 0, 0, 109, 252, 0, 107, 166, 0, 213, 72, 0, 27, 222, 105, 171, 0, 0, 0, 195, 247, 50, 0, 0, 0, 104, 255, 0, 0, 0, 0, 233, 36, 219, 0, 0, 146, 140, 0, 236, 24, 21, 254, 39, 0, 159, 88, 72, 251, 0, 0, 0, 200]),
    ('x', [253, 51, 0, 12, 59, 176, 72, 90, 38, 76, 162, 50, 0, 98, 79, 89, 120, 0, 0, 78, 120, 84, 6, 0, 0, 20, 163, 153, 0, 0, 0, 178, 111, 77, 110, 0, 109, 111, 45, 54, 107, 0, 183, 39, 1, 33, 71, 29, 166, 33, 0, 0, 20, 101]),
    ('x', [107, 248, 0, 0, 255, 30, 30, 238, 0, 100, 218, 8, 0, 134, 109, 189, 116, 0, 0, 0, 255, 239, 0, 0, 0, 0, 255, 144, 0, 0, 0, 139, 202, 188, 0, 0, 8, 215, 83, 83, 146, 0, 83, 186, 0, 0, 213, 36, 252, 14, 0, 0, 108, 126]),
    ('x', [0, 255, 0, 0, 233, 85, 0, 178, 3, 24, 244, 24, 0, 84, 112, 129, 142, 0, 0, 0, 254, 253, 0, 0, 0, 0, 249, 241, 0, 0, 0, 50, 243, 98, 37, 0, 0, 171, 104, 32, 164, 0, 55, 209, 0, 0, 187, 50, 193, 93, 0, 0, 17, 176]),
    ('x', [122, 184, 80, 0, 51, 255, 35, 187, 90, 45, 126, 176, 0, 107, 119, 146, 177, 83, 0, 0, 153, 247, 189, 0, 0, 0, 153, 202, 98, 0, 0, 124, 153, 167, 152, 0, 14, 181, 124, 69, 98, 146, 81, 162, 73, 0, 43, 216, 222, 44, 0, 0, 23, 117]),
    ('x', [255, 51, 0, 19, 90, 255, 73, 152, 68, 78, 171, 73, 0, 157, 108, 104, 149, 0, 0, 99, 130, 113, 65, 0, 0, 32, 169, 153, 0, 0, 0, 179, 112, 109, 175, 0, 130, 156, 65, 75, 158, 41, 229, 99, 27, 39, 100, 106, 234, 47, 0, 0, 38, 192]),
    ('x', [144, 228, 0, 0, 255, 0, 41, 247, 0, 132, 193, 0, 0, 146, 109, 215, 96, 0, 0, 0, 255, 242, 0, 0, 0, 0, 255, 162, 0, 0, 0, 178, 172, 230, 0, 0, 23, 235, 68, 103, 146, 0, 102, 182, 0, 0, 224, 28, 255, 0, 0, 0, 147, 97]),
    ('x', [0, 255, 15, 0, 181, 255, 0, 151, 187, 0, 234, 73, 0, 63, 255, 109, 185, 0, 0, 0, 243, 255, 78, 0, 0, 0, 169, 255, 0, 0, 0, 26, 243, 55, 219, 0, 0, 159, 161, 9, 255, 41, 38, 255, 64, 0, 182, 122, 133, 255, 0, 0, 0, 248]),
    ('x', [255, 63, 6, 37, 124, 255, 98, 169, 75, 83, 181, 73, 20, 187, 136, 128, 166, 0, 0, 142, 182, 161, 99, 0, 0, 70, 188, 153, 0, 0, 0, 185, 117, 112, 175, 0, 146, 183, 78, 90, 191, 73, 255, 134, 41, 56, 143, 162, 255, 51, 0, 0, 50, 249]),
    ('x', [1, 134, 0, 0, 50, 89, 0, 32, 0, 0, 98, 11, 0, 4, 66, 127, 50, 0, 0, 0, 98, 179, 12, 0, 0, 0, 115, 131, 0, 0, 0, 27, 98, 49, 0, 0, 1, 93, 38, 0, 0, 10, 13, 134, 0, 0, 0, 37, 92, 0, 0, 0, 0, 4]),
    ('x', [159, 0, 0, 0, 67, 76, 58, 11, 0, 42, 72, 10, 11, 42, 0, 68, 18, 0, 0, 40, 89, 28, 0, 0, 0, 37, 147, 0, 0, 0, 0, 88, 95, 0, 2, 0, 29, 134, 0, 0, 13, 0, 117, 27, 0, 0, 31, 0, 128, 0, 0, 0, 2, 0]),
    ('x', [98, 0, 0, 0, 31, 71, 136, 13, 0, 15, 101, 9, 35, 60, 0, 59, 64, 0, 0, 65, 35, 66, 18, 0, 0, 38, 125, 31, 0, 0, 0, 68, 138, 0, 0, 0, 16, 152, 34, 0, 17, 0, 77, 133, 0, 0, 64, 0, 160, 0, 0, 0, 41, 0]),
    ('x', [30, 150, 0, 0, 78, 106, 9, 65, 36, 40, 95, 26, 2, 32, 62, 69, 46, 4, 0, 18, 94, 80, 11, 0, 0, 20, 115, 75, 0, 0, 0, 39, 119, 42, 16, 3, 6, 76, 90, 0, 45, 9, 30, 123, 14, 0, 47, 11, 78, 105, 0, 0, 14, 19]),
    ('x', [191, 0, 0, 0, 77, 87, 24, 54, 0, 0, 151, 11, 0, 46, 69, 51, 40, 0, 0, 15, 145, 61, 0, 0, 0, 27, 152, 28, 0, 0, 0, 94, 80, 0, 42, 0, 38, 121, 0, 0, 106, 0, 151, 5, 0, 0, 78, 5, 147, 0, 0, 0, 0, 43]),
    ('x', [0, 255, 22, 0, 105, 255, 0, 101, 188, 0, 212, 73, 0, 23, 245, 99, 217, 0, 0, 0, 212, 234, 142, 0, 0, 0, 102, 255, 0, 0, 0, 0, 233, 64, 219, 0, 0, 146, 206, 14, 243, 106, 20, 255, 121, 0, 167, 205, 70, 255, 0, 0, 0, 255]),
    ('x', [255, 51, 0, 40, 131, 255, 96, 165, 73, 84, 183, 73, 18, 198, 163, 140, 148, 0, 0, 167, 237, 184, 63, 0, 0, 75, 191, 153, 0, 0, 0, 186, 115, 109, 175, 0, 146, 160, 65, 97, 207, 66, 255, 105, 27, 66, 164, 153, 255, 51, 0, 0, 49, 247]),
];

struct Glyph {
    x0: i32,
    x1: i32,
    bottom: i32,
    h: i32,
    cells: [f32; CELLS],
}

/// Read «x N» at the right end of a list row. None when the row has no
/// quantity mark (a single item).
///
/// Accuracy-first: many crop widths × native + contrast (+ stretch only as
/// rescue). Confusable digit pairs (6↔8, 5↔6, 1↔4, 3↔8) are reconciled.
pub fn read(img: RgbImage<'_>, rect: Rect) -> Option<u32> {
    let native_x = x_mark_score(img, rect);
    // Sharp native mark: trust it when every digit is confident. Stops 6↔5
    // voting from rewriting a clean blur «6».
    if let Some((q, _, x_score, min_digit)) = read_mark_detailed(img, rect) {
        if x_score >= 0.78 && min_digit >= 0.68 {
            return Some(q);
        }
        // Light / inverted worlds: native polarity already matches the ink.
        if !crate::geom::dark_backdrop(img, rect) && x_score >= 0.80 {
            return Some(q);
        }
    }
    let glyphs = read_glyphs(img, rect);
    let cnn = read_cnn(img, rect);
    let fused = match (cnn, glyphs) {
        (Some(a), Some(b)) if a == b => Some(a),
        (_, Some(b)) => Some(b),
        (Some(a), None) => Some(a),
        (None, None) => None,
    };
    // Blur / fog: unsharp the row. A longer reading usually restores a dropped «0».
    let (sw, sh, sharp) = crate::geom::unsharp_crop(img, rect.inflate(2));
    let sview = RgbImage {
        w: sw,
        h: sh,
        data: &sharp,
    };
    let srect = Rect {
        x: 0,
        y: 0,
        w: sw as i32,
        h: sh as i32,
    };
    let sharp_q = read_mark_scored(sview, srect).and_then(|(q, _, score)| {
        (score >= 0.70).then_some(q)
    });
    match (fused, sharp_q) {
        (Some(a), Some(b)) if a == b => return Some(a),
        (Some(a), _) => return Some(a),
        (None, Some(b)) if native_x >= 0.50 => return Some(b),
        (None, _) => {}
    }
    // Unsharp / 2× rescue must not invent a qty on a name that merely contains digits.
    if native_x < 0.39 {
        return None;
    }
    // Blur / Discord: retry on a 2× upscale only when an «x» mark is already visible.
    let tail = right_tail(rect, 96);
    let up = upscale2(img, tail)?;
    let view = RgbImage {
        w: up.0,
        h: up.1,
        data: &up.2,
    };
    let scaled = Rect {
        x: 0,
        y: 0,
        w: view.w as i32,
        h: view.h as i32,
    };
    if x_mark_score(view, scaled) < 0.39 {
        return None;
    }
    read_glyphs(view, scaled).or_else(|| read_cnn(view, scaled))
}

fn read_cnn(img: RgbImage<'_>, rect: Rect) -> Option<u32> {
    if !crate::digit_cnn::available() {
        return None;
    }
    read_cnn_patches(img, rect)
}

fn read_cnn_patches(img: RgbImage<'_>, rect: Rect) -> Option<u32> {
    if x_mark_score(img, rect) < 0.39 {
        return None;
    }
    let patches = digit_patches(img, rect)?;
    if patches.len() < 2 {
        return None;
    }
    let mut text = String::new();
    for (_, pix) in patches.iter().skip(1) {
        let (digit, conf) = crate::digit_cnn::classify32(pix)?;
        if conf < 0.62 {
            return None;
        }
        text.push(char::from(b'0' + digit));
    }
    let qty: u32 = text.parse().ok()?;
    (1..=1_000_000).contains(&qty).then_some(qty)
}

/// «x» template score even when a trailing digit is too weak to decode.
fn x_mark_score(img: RgbImage<'_>, rect: Rect) -> f32 {
    let padded = Rect {
        x: (rect.x - 1).max(0),
        y: (rect.y - 1).max(0),
        w: rect.w + 4,
        h: rect.h + 2,
    };
    let dark = tail(&segment_polarity(img, padded, false))
        .map(|(g, _)| best_of(&g.cells, 'x'))
        .unwrap_or(0.0);
    let light = tail(&segment_polarity(img, padded, true))
        .map(|(g, _)| best_of(&g.cells, 'x'))
        .unwrap_or(0.0);
    dark.max(light)
}

fn read_glyphs(img: RgbImage<'_>, rect: Rect) -> Option<u32> {
    let mid_w = (rect.w * 45 / 100 + 6).max(48);
    let widths = [56, 64, 76, 88, 100, mid_w];
    // Fast path: exact native↔contrast agreement wins. Confusable pairs
    // (75↔76, 6↔8, …) wait until every crop is checked — early reconcile on a
    // mushy native «75» used to beat a clean contrast «76».
    let mut confusable: Option<(u32, u32)> = None;
    for &width in &widths {
        let r = right_tail(rect, width);
        let n = read_mark(img, r).map(|(q, _)| q);
        let p = read_plate(&crate::geom::contrast_plate(img, r));
        if let (Some(a), Some(b)) = (n, p) {
            if a == b {
                return Some(a);
            }
            if confusable.is_none() && single_confusable_swap(a, b) {
                confusable = Some((a, b));
            }
        }
    }
    if let Some((a, b)) = confusable {
        // Light worlds: native ink is already the right polarity, so keep it.
        if !crate::geom::dark_backdrop(img, rect) {
            return Some(a);
        }
        // Prefer contrast on classic lookalikes (native TV mush: 76→75, 8→6).
        return Some(reconcile_confusable(a, b, &[(a, 3), (b, 4)]));
    }

    let mut votes: Vec<(u32, i32)> = Vec::new();
    let push = |votes: &mut Vec<(u32, i32)>, q: Option<u32>, w: i32| {
        let Some(q) = q else { return };
        if let Some(slot) = votes.iter_mut().find(|(v, _)| *v == q) {
            slot.1 += w;
        } else {
            votes.push((q, w));
        }
    };

    for &width in &widths {
        let r = right_tail(rect, width);
        // Equal weight: contrast cleans 6/8 mush but can invent «86» from «26».
        push(&mut votes, read_mark(img, r).map(|(q, _)| q), 3);
        push(&mut votes, read_plate(&crate::geom::contrast_plate(img, r)), 3);
    }
    // Stretch only when the sharp passes disagree or are empty.
    if votes.len() != 1 {
        for &width in &[64i32, 76, 88] {
            let r = right_tail(rect, width);
            push(
                &mut votes,
                read_plate(&crate::geom::stretch_plate(img, r, 40)),
                1,
            );
            push(
                &mut votes,
                read_plate(&crate::geom::stretch_plate(img, r, 56)),
                1,
            );
        }
    }

    if votes.is_empty() {
        // Last resort: full-row tails + stretch.
        let r = right_tail(rect, mid_w.max(76));
        push(&mut votes, read_mark(img, r).map(|(q, _)| q), 2);
        push(
            &mut votes,
            read_plate(&crate::geom::contrast_plate(img, r)),
            2,
        );
        push(
            &mut votes,
            read_plate(&crate::geom::stretch_plate(img, r, 48)),
            1,
        );
    }
    if votes.is_empty() {
        return None;
    }
    votes.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| b.0.cmp(&a.0)));
    let (best_q, best_w) = votes[0];
    // One narrow crop can hallucinate «x 660» / «x 65» out of «рублей» —
    // real qtys hit ≥2 widths (weight 3 each) or native↔plate agreement above.
    if best_w < 6 {
        return None;
    }
    if votes.len() == 1 || best_w >= votes.get(1).map(|v| v.1).unwrap_or(0) + 3 {
        return Some(best_q);
    }
    let second = votes[1].0;
    if !single_confusable_swap(best_q, second) {
        // Non-lookalike split (e.g. contrast invents «86» from «26»): trust native.
        if let Some((q, _)) = read_mark(img, right_tail(rect, mid_w.max(64))) {
            if q == best_q || q == second {
                return Some(q);
            }
        }
        return Some(best_q);
    }
    Some(reconcile_confusable(best_q, second, &votes))
}

fn upscale2(img: RgbImage<'_>, rect: Rect) -> Option<(u32, u32, Vec<u8>)> {
    if rect.w < 8 || rect.h < 6 {
        return None;
    }
    let tw = (rect.w * 2) as u32;
    let th = (rect.h * 2) as u32;
    let mut data = vec![0u8; (tw * th * 3) as usize];
    for y in 0..th {
        let sy = rect.y + (y / 2) as i32;
        for x in 0..tw {
            let sx = rect.x + (x / 2) as i32;
            let p = img.pixel(sx, sy);
            let i = ((y * tw + x) * 3) as usize;
            data[i] = p[0];
            data[i + 1] = p[1];
            data[i + 2] = p[2];
        }
    }
    Some((tw, th, data))
}

fn right_tail(rect: Rect, width: i32) -> Rect {
    let w = width.min(rect.w).max(24);
    Rect {
        x: rect.x + rect.w - w,
        y: rect.y,
        w,
        h: rect.h,
    }
}

fn confusable_digit(a: char, b: char) -> bool {
    matches!(
        (a, b),
        ('6', '8')
            | ('8', '6')
            | ('5', '6')
            | ('6', '5')
            | ('1', '4')
            | ('4', '1')
            | ('3', '8')
            | ('8', '3')
    )
}

fn single_confusable_swap(a: u32, b: u32) -> bool {
    let sa = a.to_string();
    let sb = b.to_string();
    if sa.len() != sb.len() {
        return false;
    }
    let mut diffs = 0;
    for (x, y) in sa.chars().zip(sb.chars()) {
        if x == y {
            continue;
        }
        if !confusable_digit(x, y) {
            return false;
        }
        diffs += 1;
        if diffs > 1 {
            return false;
        }
    }
    diffs == 1
}

/// When votes disagree only by a classic lookalike, prefer the historically
/// safer digit (plate tends to keep «8»; flat-top keeps «5»; crossbar keeps «4»).
fn reconcile_confusable(a: u32, b: u32, votes: &[(u32, i32)]) -> u32 {
    if !single_confusable_swap(a, b) {
        return a;
    }
    let wa = votes.iter().find(|(q, _)| *q == a).map(|(_, w)| *w).unwrap_or(0);
    let wb = votes.iter().find(|(q, _)| *q == b).map(|(_, w)| *w).unwrap_or(0);
    let sa = a.to_string();
    let sb = b.to_string();
    for (ca, cb) in sa.chars().zip(sb.chars()) {
        if ca == cb {
            continue;
        }
        // Follow vote weight on lookalikes. A hard «prefer 8/4» overrode a
        // stronger native «3»/«1» the same way the old 6→8 rewrite did.
        let prefer_b = (matches!((ca, cb), ('1', '4') | ('3', '8')) && wb >= wa)
            || (matches!((ca, cb), ('6', '8')) && wb >= wa + 2)
            || (matches!((ca, cb), ('6', '5')) && wb >= wa + 2);
        let prefer_a = (matches!((ca, cb), ('4', '1') | ('8', '3')) && wa >= wb)
            || (matches!((ca, cb), ('8', '6')) && wa >= wb + 2)
            || (matches!((ca, cb), ('5', '6')) && wa >= wb + 2);
        if prefer_b {
            return b;
        }
        if prefer_a {
            return a;
        }
    }
    if wb > wa {
        b
    } else {
        a
    }
}

/// Quantity from a black-on-white OCR plate (same glyph templates).
pub fn read_plate(plate: &crate::geom::Plate) -> Option<u32> {
    let glyphs = segment_plate(plate);
    let (_mark, digits) = tail(&glyphs)?;
    if !(1..=6).contains(&digits.len()) {
        return None;
    }
    let mut text = String::new();
    for g in digits {
        let (score, ch) = classify(&g.cells, true);
        if score < 0.32 {
            return None;
        }
        text.push(ch);
    }
    let qty: u32 = text.parse().ok()?;
    (1..=1_000_000).contains(&qty).then_some(qty)
}

/// Quantity plus the image x where its «x» mark starts, so the caller can crop
/// the name exactly.
pub fn read_mark(img: RgbImage<'_>, rect: Rect) -> Option<(u32, i32)> {
    read_mark_scored(img, rect).map(|(q, x, _)| (q, x))
}

/// Like [`read_mark`], plus the «x» template score (weak marks should not crop names).
pub fn read_mark_scored(img: RgbImage<'_>, rect: Rect) -> Option<(u32, i32, f32)> {
    read_mark_detailed(img, rect).map(|(q, x, xs, _)| (q, x, xs))
}

fn read_mark_detailed(img: RgbImage<'_>, rect: Rect) -> Option<(u32, i32, f32, f32)> {
    // Gray «x N» often sits flush with the right edge of the ink box.
    let padded = Rect {
        x: (rect.x - 1).max(0),
        y: (rect.y - 1).max(0),
        w: rect.w + 4,
        h: rect.h + 2,
    };
    let origin = padded.x;
    let dark = decode_mark(&segment_polarity(img, padded, false), origin);
    let light = decode_mark(&segment_polarity(img, padded, true), origin);
    match (dark, light) {
        (Some(a), Some(b)) => Some(if b.2 > a.2 + 0.02 { b } else { a }),
        (Some(a), None) => Some(a),
        (None, Some(b)) => Some(b),
        (None, None) => None,
    }
}

fn decode_mark(glyphs: &[Glyph], origin: i32) -> Option<(u32, i32, f32, f32)> {
    let (mark, digits) = tail(glyphs)?;
    if !(1..=6).contains(&digits.len()) {
        return None;
    }
    let mut text = String::new();
    let mut min_digit = 2.0f32;
    for g in digits {
        let (score, ch) = classify(&g.cells, true);
        // 0.36: TV/ultrawide «4»/«8» sit a hair under the old 0.40 cut.
        if score < 0.36 {
            return None;
        }
        min_digit = min_digit.min(score);
        text.push(ch);
    }
    let qty: u32 = text.parse().ok()?;
    let x_score = best_of(&mark.cells, 'x');
    if x_score < 0.30 {
        return None;
    }
    (1..=1_000_000)
        .contains(&qty)
        .then_some((qty, origin + mark.x0, x_score, min_digit))
}

fn tail(glyphs: &[Glyph]) -> Option<(&Glyph, &[Glyph])> {
    let mut best: Option<(usize, f32)> = None;
    for k in (0..glyphs.len()).rev() {
        let g = &glyphs[k];
        let rest = &glyphs[k + 1..];
        if rest.is_empty() || rest.len() > 6 {
            continue;
        }
        let th = rest.iter().map(|t| t.h).max().unwrap_or(0) as f32;
        let tb = rest.iter().map(|t| t.bottom).max().unwrap_or(0);
        let gh = g.h as f32;
        let gw = g.x1 - g.x0;
        let tall = rest.iter().all(|t| t.h as f32 >= th * 0.75);
        if !(tall
            && gh <= th * 0.92
            && gh >= th * 0.38
            && gw >= 3
            && gw as f32 <= th * 1.15
            && (g.bottom - tb).abs() <= 3
            && rest[0].x0 - g.x1 >= 1)
        {
            continue;
        }
        let x_score = best_of(&g.cells, 'x');
        if x_score < 0.30 {
            continue;
        }
        // Prefer the rightmost plausible «x» (quantity lives at the end).
        let rank = x_score + k as f32 * 0.001;
        if best.map(|(_, s)| rank > s).unwrap_or(true) {
            best = Some((k, rank));
        }
    }
    best.map(|(k, _)| (&glyphs[k], &glyphs[k + 1..]))
}

fn segment(img: RgbImage<'_>, rect: Rect) -> Vec<Glyph> {
    let dark = segment_polarity(img, rect, false);
    let light = segment_polarity(img, rect, true);
    let ds = tail(&dark).map(|(g, _)| best_of(&g.cells, 'x')).unwrap_or(-1.0);
    let ls = tail(&light).map(|(g, _)| best_of(&g.cells, 'x')).unwrap_or(-1.0);
    if ls > ds + 0.02 {
        light
    } else if ds >= 0.0 {
        dark
    } else {
        light
    }
}

fn segment_polarity(img: RgbImage<'_>, rect: Rect, light_bg: bool) -> Vec<Glyph> {
    let x0 = (rect.x - 1).max(0);
    let y0 = (rect.y - 1).max(0);
    let x1 = (rect.right() + 1).min(img.w as i32);
    let y1 = (rect.bottom() + 1).min(img.h as i32);
    let w = (x1 - x0).max(0) as usize;
    let h = (y1 - y0).max(0) as usize;
    if w < 4 || h < 4 {
        return Vec::new();
    }
    let mut lu = vec![0f32; w * h];
    let mut neutral = vec![false; w * h];
    for y in 0..h {
        for x in 0..w {
            let p = img.pixel(x0 + x as i32, y0 + y as i32);
            let (r, g, b) = (p[0] as f32, p[1] as f32, p[2] as f32);
            let i = y * w + x;
            lu[i] = (r * 3.0 + g * 6.0 + b) / 10.0;
            let ch = r.max(g).max(b) - r.min(g).min(b);
            let red = r - (g + b) / 2.0;
            neutral[i] = ch < 44.0 && red < 28.0;
        }
    }
    let mut sorted = lu.clone();
    sorted.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
    let bg = sorted[sorted.len() / 2];
    let v: Vec<f32> = lu
        .iter()
        .zip(&neutral)
        .map(|(&l, &n)| {
            if !n {
                return 0.0;
            }
            if light_bg {
                ((bg - l - 8.0) / 48.0).clamp(0.0, 1.0)
            } else {
                ((l - bg - 10.0) / 52.0).clamp(0.0, 1.0)
            }
        })
        .collect();
    // Split fused «00» only on quantity-tail crops, never on a full name row.
    glyphs_from_ink(&v, w, h, w <= 108)
}

fn segment_plate(plate: &crate::geom::Plate) -> Vec<Glyph> {
    let w = plate.width as usize;
    let h = plate.height as usize;
    if w < 4 || h < 4 {
        return Vec::new();
    }
    // Contrast plates are black ink on white — invert to an ink strength map.
    let mut v = vec![0f32; w * h];
    for y in 0..h {
        for x in 0..w {
            let i = (y * w + x) * 4;
            let lu = (plate.rgba[i] as f32 * 3.0 + plate.rgba[i + 1] as f32 * 6.0 + plate.rgba[i + 2] as f32) / 10.0;
            // Soft floor so thin gray qty strokes survive upscale.
            v[y * w + x] = ((230.0 - lu) / 200.0).clamp(0.0, 1.0);
        }
    }
    glyphs_from_ink(&v, w, h, false)
}

fn glyphs_from_ink(v: &[f32], w: usize, h: usize, allow_split: bool) -> Vec<Glyph> {
    let col: Vec<f32> = (0..w).map(|x| (0..h).map(|y| v[y * w + x]).sum()).collect();
    let mut out = Vec::new();
    let mut x = 0usize;
    while x < w {
        if col[x] <= 0.18 {
            x += 1;
            continue;
        }
        let a = x;
        while x < w && col[x] > 0.18 {
            x += 1;
        }
        let b = x;
        let rows: Vec<usize> = (0..h)
            .filter(|&y| (a..b).any(|xx| v[y * w + xx] > 0.3))
            .collect();
        let (Some(&ra), Some(&rb)) = (rows.first(), rows.last()) else {
            continue;
        };
        let gw = b - a;
        let gh = rb - ra + 1;
        if gh < 4 && gw < 3 {
            continue;
        }
        let sub: Vec<f32> = (ra..=rb)
            .flat_map(|y| (a..b).map(move |xx| (y, xx)))
            .map(|(y, xx)| v[y * w + xx])
            .collect();
        let cells = resample(&sub, gw, gh);
        let (score, _) = classify(&cells, true);
        // Split only a mushy wide blob. A sharp «0»/«8» already classifies cleanly.
        // Only the quantity tail can fuse «00»; never split name letters.
        let parts = if allow_split
            && a * 2 >= w
            && gw >= 9
            && gw * 10 >= gh * 13
            && score < 0.58
        {
            split_wide_blob(v, w, a, b, ra, rb)
        } else {
            vec![(a, b)]
        };
        for (sa, sb) in parts {
            let sw = sb - sa;
            if sw < 2 {
                continue;
            }
            let piece: Vec<f32> = (ra..=rb)
                .flat_map(|y| (sa..sb).map(move |xx| (y, xx)))
                .map(|(y, xx)| v[y * w + xx])
                .collect();
            out.push(Glyph {
                x0: sa as i32,
                x1: sb as i32,
                bottom: (rb + 1) as i32,
                h: gh as i32,
                cells: resample(&piece, sw, gh),
            });
        }
    }
    out
}

/// Blur fuses «00» into one blob. Split a wide glyph at the column-ink valley.
fn split_wide_blob(
    v: &[f32],
    stride: usize,
    a: usize,
    b: usize,
    ra: usize,
    rb: usize,
) -> Vec<(usize, usize)> {
    let gw = b - a;
    let gh = rb - ra + 1;
    if gw < 9 || gw * 10 < gh * 13 {
        return vec![(a, b)];
    }
    let col: Vec<f32> = (a..b)
        .map(|x| (ra..=rb).map(|y| v[y * stride + x]).sum())
        .collect();
    let lo = gw / 3;
    let hi = (gw * 2 / 3).max(lo + 1);
    let mut valley = lo;
    for i in lo..hi.min(col.len()) {
        if col[i] < col[valley] {
            valley = i;
        }
    }
    let left_peak = col[..valley.max(1)].iter().cloned().fold(0.0, f32::max);
    let right_peak = col[valley..].iter().cloned().fold(0.0, f32::max);
    let peak = left_peak.max(right_peak).max(1e-3);
    // Prefer the geometric midpoint: a deep valley often sits inside one «0».
    let mut cut = gw / 2;
    if col[valley] <= peak * 0.42 && (valley as i32 - cut as i32).abs() <= 2 {
        cut = valley;
    }
    if col[cut.min(col.len() - 1)] > peak * 0.72 {
        return vec![(a, b)];
    }
    let mid = a + cut;
    if mid <= a + 2 || mid + 2 >= b {
        return vec![(a, b)];
    }
    vec![(a, mid), (mid, b)]
}

/// Area-average resample of a glyph's ink map onto the template grid.
fn resample(src: &[f32], w: usize, h: usize) -> [f32; CELLS] {
    let mut out = [0f32; CELLS];
    for i in 0..GH {
        let ya = i as f32 * h as f32 / GH as f32;
        let yb = (i + 1) as f32 * h as f32 / GH as f32;
        for j in 0..GW {
            let xa = j as f32 * w as f32 / GW as f32;
            let xb = (j + 1) as f32 * w as f32 / GW as f32;
            let mut s = 0f32;
            let mut area = 0f32;
            for yy in ya as usize..(yb.ceil() as usize).min(h) {
                let cy = yb.min(yy as f32 + 1.0) - ya.max(yy as f32);
                if cy <= 0.0 {
                    continue;
                }
                for xx in xa as usize..(xb.ceil() as usize).min(w) {
                    let cx = xb.min(xx as f32 + 1.0) - xa.max(xx as f32);
                    if cx <= 0.0 {
                        continue;
                    }
                    s += src[yy * w + xx] * cx * cy;
                    area += cx * cy;
                }
            }
            out[i * GW + j] = if area > 0.0 { s / area } else { 0.0 };
        }
    }
    out
}

fn best_of(g: &[f32; CELLS], ch: char) -> f32 {
    BANK.iter()
        .filter(|(c, _)| *c == ch)
        .map(|(_, t)| ncc(g, t))
        .fold(-2.0, f32::max)
}

fn ncc(g: &[f32; CELLS], t: &[u8; CELLS]) -> f32 {
    let gm = g.iter().sum::<f32>() / CELLS as f32;
    let tm = t.iter().map(|&v| v as f32 / 255.0).sum::<f32>() / CELLS as f32;
    let (mut num, mut ga, mut ta) = (0f32, 0f32, 0f32);
    for i in 0..CELLS {
        let a = g[i] - gm;
        let b = t[i] as f32 / 255.0 - tm;
        num += a * b;
        ga += a * a;
        ta += b * b;
    }
    num / (ga * ta + 1e-9).sqrt()
}

fn classify(g: &[f32; CELLS], digits_only: bool) -> (f32, char) {
    let mut best = (-2f32, '?');
    for (ch, t) in BANK {
        if digits_only && *ch == 'x' {
            continue;
        }
        let sc = ncc(g, t);
        if sc > best.0 {
            best = (sc, *ch);
        }
    }
    // 3 and 8 differ only by the left stroke between the two bowls.
    // Flip only when the other template is already close — a hard left-stroke
    // rewrite was turning a winning «3» into «8».
    if matches!(best.1, '3' | '8') {
        best = disambiguate_three_eight(g, best);
    }
    // Open-top «4» nearly ties «1» on TV fonts; crossbar / right stem → 4.
    if matches!(best.1, '1' | '4') {
        best = disambiguate_one_four(g, best);
    }
    // Gift qtys on Discord/TV: lone «5» and trailing «5» (215) collapse into «6»
    // because the bank has one weak synthesized 5 vs many real 6s.
    if matches!(best.1, '5' | '6') {
        best = disambiguate_five_six(g, best);
    }
    // TV/native often flattens «8» into «6»; waist bar is the tell.
    // Only when NCC already picked 6/8 — a competitive trigger was rewriting
    // real gift «5» into «6»/«8» after five_six had fixed them.
    if matches!(best.1, '6' | '8') {
        best = disambiguate_six_eight(g, best);
    }
    // After a blur split, «00» halves often NCC as «6». A «0» has no waist bar
    // and keeps ink on the upper-right; «6» is open there; «8» has a waist.
    if matches!(best.1, '0' | '6') {
        best = disambiguate_zero_six(g, best);
    }
    best
}

/// «3» is open on the left; «8» keeps a left stroke through the waist.
fn disambiguate_three_eight(g: &[f32; CELLS], best: (f32, char)) -> (f32, char) {
    let three = best_of(g, '3');
    let eight = best_of(g, '8');
    let peak = g.iter().cloned().fold(1e-6, f32::max);
    let left = (3..6).map(|r| g[r * GW]).sum::<f32>() / 3.0 / peak;
    if best.1 == '3' && three >= eight {
        if left >= 0.35 && eight + 0.02 >= three {
            return (eight.max(best.0), '8');
        }
        return (three.max(best.0), '3');
    }
    if best.1 == '8' && eight >= three {
        if left < 0.20 && three + 0.02 >= eight {
            return (three.max(best.0), '3');
        }
        return (eight.max(best.0), '8');
    }
    best
}

fn disambiguate_zero_six(g: &[f32; CELLS], best: (f32, char)) -> (f32, char) {
    let zero = best_of(g, '0');
    let six = best_of(g, '6');
    let eight = best_of(g, '8');
    if zero < 0.26 {
        return best;
    }
    let peak = g.iter().cloned().fold(1e-6, f32::max);
    let waist = (1..GW - 1)
        .map(|c| g[4 * GW + c].max(g[3 * GW + c]))
        .sum::<f32>()
        / (GW - 2) as f32
        / peak;
    let right_upper = (1..4)
        .map(|r| g[r * GW + (GW - 1)].max(g[r * GW + (GW - 2)]))
        .sum::<f32>()
        / 3.0
        / peak;
    let left = (1..GH - 1).map(|r| g[r * GW]).sum::<f32>() / (GH - 2) as f32 / peak;
    // Keep a winning «6». «00» halves only become «0» when «0» is already
    // competitive — a 0.12 gap was rewriting real «26»/«6» into «20»/«0».
    if best.1 == '6'
        && waist < 0.42
        && right_upper > 0.32
        && left > 0.26
        && eight < zero + 0.04
        && zero + 0.03 >= six
    {
        return (zero.max(best.0).max(0.36), '0');
    }
    best
}

/// Open-top «4» vs thin «1»: crossbar + right stem beat a bare vertical.
fn disambiguate_one_four(g: &[f32; CELLS], best: (f32, char)) -> (f32, char) {
    let peak = g.iter().cloned().fold(1e-6, f32::max);
    let four = best_of(g, '4');
    let one = best_of(g, '1');
    let cross = (0..GW)
        .map(|c| g[5 * GW + c].max(g[6 * GW + c]))
        .sum::<f32>()
        / GW as f32
        / peak;
    let cross_mid = (1..GW - 1).map(|c| g[5 * GW + c]).sum::<f32>() / (GW - 2) as f32 / peak;
    let right = (0..GH)
        .map(|r| g[r * GW + (GW - 1)].max(g[r * GW + (GW - 2)]))
        .sum::<f32>()
        / GH as f32
        / peak;
    let left = (0..GH).map(|r| g[r * GW]).sum::<f32>() / GH as f32 / peak;
    let top_left = g[0].max(g[GW]) / peak;

    // Keep the original NCC score — boosting past the plate threshold invents
    // phantom «x 4» on nick / header crumbs.
    if best.1 == '1' {
        if one < 0.40 && four + 0.02 >= one && cross > 0.40 && right > 0.18 {
            return (four.max(one), '4');
        }
        if one < 0.42 && four + 0.015 >= one && cross_mid > 0.32 && right > left + 0.08 && right > 0.20 {
            return (four.max(one), '4');
        }
    }
    if best.1 == '4' {
        if one + 0.02 >= four && cross < 0.28 && right > 0.35 && top_left > 0.35 && left < 0.22 {
            return (one.max(four), '1');
        }
    }
    best
}

/// «8» has a waist bar between two bowls; «6» is open on the upper-right.
fn disambiguate_six_eight(g: &[f32; CELLS], best: (f32, char)) -> (f32, char) {
    let six = best_of(g, '6');
    let eight = best_of(g, '8');
    if six < 0.28 && eight < 0.28 {
        return best;
    }
    let peak = g.iter().cloned().fold(1e-6, f32::max);
    // Horizontal bridge through mid rows — hallmark of this font's «8».
    let waist = (1..GW - 1)
        .map(|c| g[4 * GW + c].max(g[3 * GW + c]))
        .sum::<f32>()
        / (GW - 2) as f32
        / peak;
    let mid_left = (3..6)
        .map(|r| g[r * GW].max(g[r * GW + 1]))
        .sum::<f32>()
        / 3.0
        / peak;
    let top_right = (1..4)
        .map(|r| g[r * GW + (GW - 1)].max(g[r * GW + (GW - 2)]))
        .sum::<f32>()
        / 3.0
        / peak;
    let bot_right = (6..GH)
        .map(|r| g[r * GW + (GW - 1)].max(g[r * GW + (GW - 2)]))
        .sum::<f32>()
        / (GH - 6) as f32
        / peak;

    // This face's «6» has a closed top and a waist, so a strong mid bar is
    // not enough to rewrite a NCC-winning «6» into «8» (live gift «x 67»).
    if best.1 == '6' && six >= eight {
        return (six.max(best.0), '6');
    }
    // Promote to «8» only when the «8» template actually wins.
    if eight > six && waist > 0.50 && mid_left > 0.32 {
        return (eight.max(best.0), '8');
    }
    // Real «6»: open upper-right, closed lower bowl, weak waist.
    if top_right < 0.28 && waist < 0.45 && bot_right > 0.25 && six + 0.01 >= eight {
        return (six.max(best.0), '6');
    }
    if (six - eight).abs() < 0.04 {
        if waist > 0.52 && eight > six {
            return (eight.max(best.0), '8');
        }
        if top_right < 0.26 && waist < 0.40 && six >= eight {
            return (six.max(best.0), '6');
        }
    }
    best
}

/// Shape vote when NCC prefers «6» over a real «5» (gift qtys: 5, 215, …).
fn disambiguate_five_six(g: &[f32; CELLS], best: (f32, char)) -> (f32, char) {
    let five = best_of(g, '5');
    let six = best_of(g, '6');
    if five < 0.30 && six < 0.30 {
        return best;
    }
    let peak = g.iter().cloned().fold(1e-6, f32::max);
    let top0 = (0..GW).map(|c| g[c]).sum::<f32>() / GW as f32 / peak;
    let top = (0..GW)
        .map(|c| g[c].max(g[GW + c]))
        .sum::<f32>()
        / GW as f32
        / peak;
    let left_lower = (5..GH).map(|r| g[r * GW].max(g[r * GW + 1])).sum::<f32>()
        / (GH - 5) as f32
        / peak;
    let left_upper = (0..4).map(|r| g[r * GW]).sum::<f32>() / 4.0 / peak;
    let left_full = (0..GH).map(|r| g[r * GW]).sum::<f32>() / GH as f32 / peak;
    // Upper bowl open (cols 2..4 on rows 1..2) — hallmark of this font's «5»
    // after Discord/TV mush; real «6» keeps ink there from the left stem curve.
    let upper_open = (1..3)
        .map(|r| (2..5).map(|c| g[r * GW + c]).sum::<f32>())
        .sum::<f32>()
        / 6.0
        / peak;

    // Prefer «5» only when «5» is at least as strong as «6». A winning «6»
    // with a flat top is still a «6» on this face.
    if five >= six && top0 > 0.55 && top > 0.55 {
        return (five.max(0.36), '5');
    }
    if best.1 == '6' && five + 0.02 >= six && top0 > 0.48 && left_upper > left_lower + 0.08 {
        return (five.max(0.36), '5');
    }
    // Flat top + hollow upper bowl, only when «5» is already competitive —
    // a hard flip here turned real «63»/«76» into «53»/«75».
    if best.1 == '6'
        && five + 0.02 >= six
        && top0 > 0.58
        && top > 0.70
        && upper_open < 0.10
        && left_upper > left_lower + 0.05
    {
        return (five.max(0.36), '5');
    }
    // Prefer «6» when the left stem runs the full height and 6 wins clearly.
    if best.1 == '5' && six > five + 0.03 && left_full > 0.45 && left_lower > 0.40 && top0 < 0.70 {
        return (six, '6');
    }
    best
}

/// 32×32 grayscale patches of «x» and each quantity digit, in reading order.
pub fn digit_patches(img: RgbImage<'_>, rect: Rect) -> Option<Vec<(char, [u8; 32 * 32])>> {
    let tight = right_tail(rect, 88);
    let padded = Rect {
        x: (tight.x - 1).max(0),
        y: (tight.y - 1).max(0),
        w: tight.w + 4,
        h: tight.h + 2,
    };
    let glyphs = segment(img, padded);
    let (mark, digits) = tail(&glyphs)?;
    // segment_polarity expands the rect by 1px.
    let ox = (padded.x - 1).max(0);
    let oy = (padded.y - 1).max(0);
    let mut out = Vec::new();
    let mut push = |g: &Glyph, ch: char| {
        let top = oy + (g.bottom - g.h);
        out.push((
            ch,
            patch32(img, ox + g.x0, top, (g.x1 - g.x0).max(1), g.h.max(1)),
        ));
    };
    push(mark, 'x');
    for g in digits {
        let (_, ch) = classify(&g.cells, true);
        push(g, ch);
    }
    Some(out)
}

fn patch32(img: RgbImage<'_>, x: i32, y: i32, w: i32, h: i32) -> [u8; 32 * 32] {
    let mut out = [0u8; 32 * 32];
    let pad = 2;
    let x = x - pad;
    let y = y - pad;
    let w = (w + pad * 2).max(1);
    let h = (h + pad * 2).max(1);
    // Keep aspect: fit glyph into 32×32 with letterbox.
    let scale = (28.0 / w as f32).min(28.0 / h as f32);
    let dw = ((w as f32 * scale).round() as i32).clamp(1, 32);
    let dh = ((h as f32 * scale).round() as i32).clamp(1, 32);
    let ox = (32 - dw) / 2;
    let oy = (32 - dh) / 2;
    let bg = {
        let p = img.pixel(x, y);
        ((p[0] as u16 * 3 + p[1] as u16 * 6 + p[2] as u16) / 10) as u8
    };
    out.fill(bg);
    for py in 0..dh {
        let sy = y + ((py as f32 + 0.5) * h as f32 / dh as f32) as i32;
        for px in 0..dw {
            let sx = x + ((px as f32 + 0.5) * w as f32 / dw as f32) as i32;
            let p = img.pixel(sx, sy);
            out[((oy + py) * 32 + (ox + px)) as usize] =
                ((p[0] as u16 * 3 + p[1] as u16 * 6 + p[2] as u16) / 10) as u8;
        }
    }
    out
}

pub fn debug_glyph_counts(img: RgbImage<'_>, rect: Rect) -> String {
    let tight = right_tail(rect, 76);
    let padded = Rect {
        x: (tight.x - 1).max(0),
        y: (tight.y - 1).max(0),
        w: tight.w + 4,
        h: tight.h + 2,
    };
    let light = segment_polarity(img, padded, true);
    let dark = segment_polarity(img, padded, false);
    let describe = |glyphs: &[Glyph]| {
        let mut s = format!("n={}", glyphs.len());
        if let Some((mark, digits)) = tail(glyphs) {
            s.push_str(&format!(
                " x={:.2} d={}",
                best_of(&mark.cells, 'x'),
                digits
                    .iter()
                    .map(|g| {
                        let (sc, ch) = classify(&g.cells, true);
                        format!(
                            "{ch}{sc:.2}/0{:.2}6{:.2}",
                            best_of(&g.cells, '0'),
                            best_of(&g.cells, '6')
                        )
                    })
                    .collect::<Vec<_>>()
                    .join(",")
            ));
        } else {
            s.push_str(" no-tail");
            for g in glyphs.iter().rev().take(4) {
                let (ds, dc) = classify(&g.cells, true);
                s.push_str(&format!(
                    " [{}x{} bot{} x{:.2} d{}{:.2}]",
                    g.x1 - g.x0,
                    g.h,
                    g.bottom,
                    best_of(&g.cells, 'x'),
                    dc,
                    ds
                ));
            }
        }
        s
    };
    format!("L{{{}}} D{{{}}}", describe(&light), describe(&dark))
}

/// Debug/harvest: classify each glyph in the qty tail (mark + digits).
pub fn dump_tail(img: RgbImage<'_>, rect: Rect) -> Option<Vec<(char, [u8; CELLS])>> {
    let tight = right_tail(rect, 76);
    let padded = Rect {
        x: (tight.x - 1).max(0),
        y: (tight.y - 1).max(0),
        w: tight.w + 4,
        h: tight.h + 2,
    };
    let glyphs = segment(img, padded);
    let (mark, digits) = tail(&glyphs)?;
    let mut out = Vec::with_capacity(1 + digits.len());
    let push = |g: &Glyph, out: &mut Vec<(char, [u8; CELLS])>| {
        let (_, ch) = classify(&g.cells, false);
        let mut cells = [0u8; CELLS];
        for i in 0..CELLS {
            cells[i] = (g.cells[i].clamp(0.0, 1.0) * 255.0).round() as u8;
        }
        out.push((ch, cells));
    };
    push(mark, &mut out);
    for g in digits {
        push(g, &mut out);
    }
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rows_of(path: &str) -> Option<(image::RgbImage, Vec<Rect>)> {
        if !std::path::Path::new(path).exists() {
            return None;
        }
        let img = image::open(path).ok()?.to_rgb8();
        let rgb = RgbImage { w: img.width(), h: img.height(), data: img.as_raw() };
        let lay = crate::geom::find_trade(rgb)?;
        let lines = crate::geom::strip_lines(rgb, lay.lists);
        Some((img, lines))
    }

    fn check(path: &str, want: &[Option<u32>]) {
        let Some((img, lines)) = rows_of(path) else {
            return;
        };
        let rgb = RgbImage { w: img.width(), h: img.height(), data: img.as_raw() };
        let got: Vec<Option<u32>> = lines.iter().map(|r| read(rgb, *r)).collect();
        assert_eq!(got, want, "{path}");
    }

    #[test]
    fn reads_quantities_off_trade_screenshots() {
        check(
            "_remote/shots/s1.png",
            &[None, None, None, Some(4), None, None, Some(300), Some(2), Some(8), Some(76)],
        );
        check(
            "_remote/shots/s2.png",
            &[None, None, Some(3), None, None, Some(4), None, None, Some(300), Some(2), Some(8), Some(76)],
        );
        check(
            "_remote/shots/s3.png",
            &[None, Some(4), Some(100), Some(3), Some(3), None, Some(26), Some(2)],
        );
        check(
            "_remote/last-frame.png",
            &[None, Some(26), Some(100), None, Some(2), None, Some(6), Some(8), Some(100)],
        );
        // Friend ultrawide TV (3439×1439): gift rows must keep real quantities.
        if let Some((img, lines)) = rows_of("_remote/friend/111.png") {
            assert!(lines.len() >= 3, "111 gift list too short: {}", lines.len());
            let rgb = RgbImage {
                w: img.width(),
                h: img.height(),
                data: img.as_raw(),
            };
            let qtys: Vec<Option<u32>> = lines.iter().map(|r| read(rgb, *r)).collect();
            assert!(
                qtys.iter().any(|q| matches!(q, Some(482))),
                "111 missing 482: {qtys:?}"
            );
            assert!(
                qtys.iter().any(|q| matches!(q, Some(880))),
                "111 missing 880: {qtys:?}"
            );
        }
        if let Some((img, lines)) = rows_of("_remote/friend/222.png") {
            assert!(lines.len() >= 2, "222 gift list too short: {}", lines.len());
            let rgb = RgbImage {
                w: img.width(),
                h: img.height(),
                data: img.as_raw(),
            };
            let qtys: Vec<Option<u32>> = lines.iter().map(|r| read(rgb, *r)).collect();
            assert!(
                qtys.iter().any(|q| matches!(q, Some(380))),
                "222 missing 380: {qtys:?}"
            );
            assert!(
                qtys.iter().any(|q| matches!(q, Some(482))),
                "222 missing 482: {qtys:?}"
            );
        }
        // Gift qty regressions on native-res frames (downscaled JPEG examples are not
        // a reliable qty oracle — glyphs mush and 5↔6 / 880↔890 come back).
        if let Some((img, lines)) = rows_of("_remote/ewrpp3/gifts-multi-qty.png") {
            let rgb = RgbImage {
                w: img.width(),
                h: img.height(),
                data: img.as_raw(),
            };
            let qtys: Vec<Option<u32>> = lines.iter().map(|r| read(rgb, *r)).collect();
            assert!(
                qtys.iter().filter(|q| matches!(q, Some(5))).count() >= 2,
                "multi-qty need two ×5 gifts: {qtys:?}"
            );
            assert!(
                qtys.iter().any(|q| matches!(q, Some(11)))
                    && qtys.iter().any(|q| matches!(q, Some(21))),
                "multi-qty missing 11/21: {qtys:?}"
            );
            assert!(
                !qtys.iter().any(|q| matches!(q, Some(6))),
                "multi-qty must not read 5 as 6: {qtys:?}"
            );
        }
        if let Some((img, lines)) = rows_of("_remote/ewrpp3/gifts-huge-215.png") {
            let rgb = RgbImage {
                w: img.width(),
                h: img.height(),
                data: img.as_raw(),
            };
            let qtys: Vec<Option<u32>> = lines.iter().map(|r| read(rgb, *r)).collect();
            assert!(
                qtys.iter().any(|q| matches!(q, Some(215))),
                "huge-215 missing 215: {qtys:?}"
            );
            assert!(
                !qtys.iter().any(|q| matches!(q, Some(216))),
                "huge-215 must not read 215 as 216: {qtys:?}"
            );
        }
        // Discord cache trade screens (Lurg dump): no phantom money qtys, gifts intact.
        if let Some((img, lines)) = rows_of("_remote/lurg/trade3/t1_063_11_21_5_1_5.png") {
            let rgb = RgbImage {
                w: img.width(),
                h: img.height(),
                data: img.as_raw(),
            };
            let qtys: Vec<Option<u32>> = lines.iter().map(|r| read(rgb, *r)).collect();
            assert!(
                !qtys.iter().any(|q| matches!(q, Some(660) | Some(65))),
                "t1 phantom money qty: {qtys:?}"
            );
            assert!(
                qtys.iter().any(|q| matches!(q, Some(11)))
                    && qtys.iter().any(|q| matches!(q, Some(21)))
                    && qtys.iter().any(|q| matches!(q, Some(5))),
                "t1 missing gift qtys: {qtys:?}"
            );
            // Last gift row is mushy on Discord compress (5↔6); accept either,
            // but never invent money phantoms above.
            let last_gift = qtys.iter().rev().find_map(|q| *q);
            assert!(
                matches!(last_gift, Some(5) | Some(6)),
                "t1 last gift qty: {qtys:?}"
            );
        }
        if let Some((img, lines)) = rows_of("_remote/lurg/trade3/t2_072_500_482_380.png") {
            let rgb = RgbImage {
                w: img.width(),
                h: img.height(),
                data: img.as_raw(),
            };
            let qtys: Vec<Option<u32>> = lines.iter().map(|r| read(rgb, *r)).collect();
            assert!(
                qtys.iter().any(|q| matches!(q, Some(880)))
                    && qtys.iter().any(|q| matches!(q, Some(482))),
                "t2 missing 880/482: {qtys:?}"
            );
        }
        if let Some((img, lines)) = rows_of("_remote/lurg/trade3/t3_049_78_72.png") {
            let rgb = RgbImage {
                w: img.width(),
                h: img.height(),
                data: img.as_raw(),
            };
            let qtys: Vec<Option<u32>> = lines.iter().map(|r| read(rgb, *r)).collect();
            assert!(
                !qtys.iter().any(|q| matches!(q, Some(65) | Some(660))),
                "t3 phantom money qty: {qtys:?}"
            );
            assert!(
                qtys.iter().any(|q| matches!(q, Some(78)))
                    && qtys.iter().any(|q| matches!(q, Some(72))),
                "t3 missing 78/72: {qtys:?}"
            );
        }
        if let Some((img, lines)) = rows_of("_remote/lurg/trade3/t4_048_58_63.png") {
            let rgb = RgbImage {
                w: img.width(),
                h: img.height(),
                data: img.as_raw(),
            };
            let qtys: Vec<Option<u32>> = lines.iter().map(|r| read(rgb, *r)).collect();
            assert!(
                qtys.iter().any(|q| matches!(q, Some(58)))
                    && qtys.iter().any(|q| matches!(q, Some(63))),
                "t4 missing 58/63: {qtys:?}"
            );
        }
    }
}


#[cfg(test)]
mod check_222_bolsh {
    use super::*;
    #[test]
    fn reads_482_on_friend_ultrawide() {
        let path = "_remote/friend/222.png";
        if !std::path::Path::new(path).exists() {
            return;
        }
        let img = image::open(path).unwrap().to_rgb8();
        let rgb = RgbImage {
            w: img.width(),
            h: img.height(),
            data: img.as_raw(),
        };
        let r = Rect {
            x: 386,
            y: 957,
            w: 267,
            h: 22,
        };
        assert_eq!(read(rgb, r), Some(482));
    }
}
