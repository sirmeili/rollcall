//! The block layout of a MIFARE Classic 1K tag.
//!
//! It has 16 sectors of 4 blocks of 16 bytes. The last block of each sector is the sector
//! trailer, which holds the keys. Scanners send only the 48 data blocks, in absolute order with
//! the trailers left out, so absolute block 4 is data block 3.

pub const BLOCK_SIZE: usize = 16;
pub const BLOCKS_PER_SECTOR: usize = 4;
pub const BLOCKS: usize = 64;
pub const DATA_BLOCKS: usize = BLOCKS - BLOCKS / BLOCKS_PER_SECTOR;
/// A whole tag, trailers included.
pub const IMAGE_SIZE: usize = BLOCKS * BLOCK_SIZE;

pub type Block = [u8; BLOCK_SIZE];

pub fn is_trailer(absolute: usize) -> bool {
    absolute % BLOCKS_PER_SECTOR == BLOCKS_PER_SECTOR - 1
}

/// Where a block is among the data blocks. The block must not be a trailer.
pub fn data_index(absolute: usize) -> usize {
    debug_assert!(!is_trailer(absolute), "block {absolute} is a trailer");
    absolute - absolute / BLOCKS_PER_SECTOR
}

/// The data blocks of a whole tag image, without its sector trailers and so without its keys.
pub fn strip_trailers(image: &[u8]) -> Result<Vec<&[u8]>, String> {
    check_size(image)?;
    let (blocks, _) = image.as_chunks::<BLOCK_SIZE>();
    Ok(blocks
        .iter()
        .enumerate()
        .filter(|(absolute, _)| !is_trailer(*absolute))
        .map(|(_, block)| block.as_slice())
        .collect())
}

pub fn check_size(image: &[u8]) -> Result<(), String> {
    if image.len() == IMAGE_SIZE {
        return Ok(());
    }
    let size = image.len();
    Err(format!("tag image must be {IMAGE_SIZE} bytes, got {size}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_index_of_a_data_block_skips_the_trailers() {
        for (absolute, index) in [(0, 0), (2, 2), (4, 3), (9, 7), (62, 47)] {
            assert_eq!(data_index(absolute), index);
        }
    }

    #[test]
    fn the_data_blocks_stay_in_order_without_the_trailers() {
        let image: Vec<u8> = (0..64).flat_map(|number| [number; BLOCK_SIZE]).collect();

        let first_bytes: Vec<u8> = strip_trailers(&image)
            .unwrap()
            .iter()
            .map(|block| block[0])
            .collect();

        let expected: Vec<u8> = (0..64).filter(|number| number % 4 != 3).collect();
        assert_eq!(first_bytes.len(), 48);
        assert_eq!(first_bytes, expected);
    }

    #[test]
    fn an_image_of_another_size_is_refused() {
        for size in [0, 1023, 1025, 4096] {
            let mistake = strip_trailers(&vec![0; size]).unwrap_err();
            assert_eq!(mistake, format!("tag image must be 1024 bytes, got {size}"));
        }
    }
}
