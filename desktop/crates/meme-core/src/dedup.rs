//! 相似偵測：pHash（DCT 8×8 的感知雜湊）與漢明距離。sha256 相同的「完全一樣」在 `ingest` 擋掉，這裡處理「看起來一樣」：
//! 同一張圖重新編碼、縮小或截圖，位元組全不同，但雜湊只差幾個位元。

use image::DynamicImage;
use image_hasher::{HashAlg, HasherConfig};

use crate::model::{MemeId, PHash};

/// 距離（相差的位元數）不超過這個值就算「很像」。
pub const NEAR_DISTANCE: u32 = 6;

/// DCT 預處理＋中位數門檻（8×8，剛好 64 位元）。門檻不能用 `HashAlg::Mean`：平均會把最大的直流項算進去，
/// 幾乎每一位元都落在平均以下，不同的圖雜湊都接近 0。200 張假圖實測 Mean 有 60% 的不同圖配對距離 ≤ 6，Median 是 1／19897。
pub fn phash(img: &DynamicImage) -> PHash {
    let hasher = HasherConfig::new()
        .hash_alg(HashAlg::Median)
        .preproc_dct()
        .to_hasher();
    let hash = hasher.hash_image(img);
    let bytes: [u8; 8] = hash
        .as_bytes()
        .try_into()
        .expect("8×8 的雜湊剛好 8 個位元組");
    PHash(u64::from_be_bytes(bytes))
}

/// 距離最小、且不超過 `NEAR_DISTANCE` 的那一張；距離一樣時取先收進來的。
pub fn nearest(candidates: &[(MemeId, PHash)], hash: PHash) -> Option<(MemeId, u32)> {
    candidates
        .iter()
        .map(|&(id, other)| (id, hash.distance(other)))
        .filter(|&(_, d)| d <= NEAR_DISTANCE)
        .min_by_key(|&(_, d)| d)
}

/// 記憶體裡的 BK 樹：漢明距離是度量，所以「距離 ≤ 6」的查詢只需要走過一小部分節點，不用逐張比對全庫。
/// 同一個雜湊（距離 0）收在同一個節點，不然一堆一模一樣的圖會把樹串成一條長鏈。
#[derive(Debug, Default)]
pub struct BkTree {
    nodes: Vec<BkNode>,
    inserted: usize,
}

#[derive(Debug)]
struct BkNode {
    hash: PHash,
    /// (收進樹的順序, 圖)；同距離時取順序小的，跟 `nearest` 的「先收的」一致。
    members: Vec<(usize, MemeId)>,
    children: Vec<(u32, usize)>,
}

impl BkTree {
    pub fn new() -> BkTree {
        BkTree::default()
    }

    pub fn len(&self) -> usize {
        self.inserted
    }

    pub fn is_empty(&self) -> bool {
        self.inserted == 0
    }

    pub fn insert(&mut self, id: MemeId, hash: PHash) {
        let order = self.inserted;
        self.inserted += 1;
        let mut at = 0;
        if self.nodes.is_empty() {
            self.nodes.push(BkNode::new(hash, order, id));
            return;
        }
        loop {
            let d = hash.distance(self.nodes[at].hash);
            if d == 0 {
                self.nodes[at].members.push((order, id));
                return;
            }
            match self.nodes[at].children.iter().find(|(cd, _)| *cd == d) {
                Some(&(_, next)) => at = next,
                None => {
                    let new = self.nodes.len();
                    self.nodes.push(BkNode::new(hash, order, id));
                    self.nodes[at].children.push((d, new));
                    return;
                }
            }
        }
    }

    /// 跟 `nearest` 同一個契約：距離最小且不超過 `NEAR_DISTANCE`，同距離取先收的。
    pub fn nearest(&self, hash: PHash) -> Option<(MemeId, u32)> {
        if self.nodes.is_empty() {
            return None;
        }
        let mut best: Option<(u32, usize, MemeId)> = None;
        let mut stack = vec![0usize];
        while let Some(at) = stack.pop() {
            let node = &self.nodes[at];
            let d = hash.distance(node.hash);
            if d <= NEAR_DISTANCE {
                let &(order, id) = node
                    .members
                    .iter()
                    .min_by_key(|(o, _)| *o)
                    .expect("節點至少一人");
                if best.is_none_or(|(bd, bo, _)| (d, order) < (bd, bo)) {
                    best = Some((d, order, id));
                }
            }
            for &(cd, child) in &node.children {
                if cd.abs_diff(d) <= NEAR_DISTANCE {
                    stack.push(child);
                }
            }
        }
        best.map(|(d, _, id)| (id, d))
    }
}

impl BkNode {
    fn new(hash: PHash, order: usize, id: MemeId) -> BkNode {
        BkNode {
            hash,
            members: vec![(order, id)],
            children: Vec::new(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn id(n: u128) -> MemeId {
        MemeId::from_parts(1, n)
    }

    #[test]
    fn nearest_picks_the_closest_within_the_limit_and_the_earlier_on_ties() {
        let target = PHash(0);
        let pool = [
            (id(1), PHash(0b1111111)),
            (id(2), PHash(0b11)),
            (id(3), PHash(0b101)),
            (id(4), PHash(u64::MAX)),
        ];
        assert_eq!(
            nearest(&pool, target),
            Some((id(2), 2)),
            "2 與 3 同距離，取先來的"
        );
        assert_eq!(nearest(&pool[..1], target), None, "7 個位元不同就超過 6");
        assert_eq!(nearest(&[], target), None);
    }

    #[test]
    fn six_bits_is_near_and_seven_is_not() {
        let six = PHash(0b11_1111);
        let seven = PHash(0b111_1111);
        assert_eq!(nearest(&[(id(1), six)], PHash(0)), Some((id(1), 6)));
        assert_eq!(nearest(&[(id(1), seven)], PHash(0)), None);
    }

    /// 回歸：用平均當門檻時，這類「漸層底＋幾個色塊」的圖幾乎全部互相接近，相似偵測就沒有意義了。
    #[test]
    fn unrelated_pictures_are_rarely_near_each_other() {
        let mut state = 12345u64;
        let mut next = move |n: u32| {
            state = state
                .wrapping_mul(6364136223846793005)
                .wrapping_add(1442695040888963407);
            ((state >> 33) as u32) % n
        };
        let pictures: Vec<DynamicImage> = (0..40)
            .map(|_| {
                let (c1, c2) = (next(256) as u8, next(256) as u8);
                let rects: Vec<_> = (0..3)
                    .map(|_| {
                        (
                            next(200),
                            next(150),
                            40 + next(120),
                            30 + next(90),
                            next(256) as u8,
                        )
                    })
                    .collect();
                DynamicImage::ImageRgb8(image::RgbImage::from_fn(320, 240, |x, y| {
                    for &(rx, ry, rw, rh, shade) in &rects {
                        if x >= rx && x < rx + rw && y >= ry && y < ry + rh {
                            return image::Rgb([shade, 255 - shade, shade / 2]);
                        }
                    }
                    image::Rgb([c1, ((x * c2 as u32) / 320) as u8, (y * 255 / 240) as u8])
                }))
            })
            .collect();
        let hashes: Vec<_> = pictures.iter().map(phash).collect();
        let pairs = hashes.len() * (hashes.len() - 1) / 2;
        let near = (0..hashes.len())
            .flat_map(|i| (0..i).map(move |j| (i, j)))
            .filter(|&(i, j)| hashes[i].distance(hashes[j]) <= NEAR_DISTANCE)
            .count();
        assert!(near * 50 < pairs, "{near}／{pairs} 對不同的圖被當成相似");
    }

    #[test]
    fn bk_tree_answers_exactly_like_the_linear_scan() {
        let mut state = 99u64;
        let mut next = move || {
            state = state
                .wrapping_mul(6364136223846793005)
                .wrapping_add(1442695040888963407);
            state
        };
        let mut pool = Vec::new();
        let mut tree = BkTree::new();
        for n in 0..1500u128 {
            // 一部分是舊雜湊翻幾個位元，這樣才有「相似」的命中；一部分完全隨機，一部分完全相同。
            let hash = match (next() % 5, pool.last()) {
                (0, Some(&(_, PHash(h)))) => PHash(h),
                (1 | 2, Some(&(_, PHash(h)))) => {
                    PHash(h ^ (1u64 << (next() % 64)) ^ (1u64 << (next() % 64)))
                }
                _ => PHash(next()),
            };
            pool.push((id(n), hash));
            tree.insert(id(n), hash);
        }
        assert_eq!(tree.len(), 1500);
        for _ in 0..400 {
            let probe = if next() % 2 == 0 {
                PHash(next())
            } else {
                PHash(pool[(next() % 1500) as usize].1.0 ^ (1u64 << (next() % 64)))
            };
            assert_eq!(tree.nearest(probe), nearest(&pool, probe), "{probe}");
        }
        assert_eq!(BkTree::new().nearest(PHash(0)), None);
    }
}
