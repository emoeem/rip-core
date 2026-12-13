//! SHA-256 字节哈希（64 位小写 hex）。
//!
//! 全仓单一实现：`sha256_hex` 是「内容哈希」的唯一口径，所有 crate 的
//! `sha256_hex`（tool-registry / intel-db / wsw-message / resource-engine）
//! 均转发到本函数，消除多份手写 hex 编码轮子。
//!
//! 口径（复用优先）：sha2（RustCrypto 0.10 稳定线，vendor 已锁定）+
//! data-encoding HEXLOWER（小写 hex，与 [`backup::sha256_file`] 同款编码器），
//! 输出 64 字符小写 hex，与 python3 `hashlib.sha256(...).hexdigest()` 等价。

use sha2::{Digest, Sha256};

/// 计算输入字节的 SHA-256，返回小写 hex（64 字符）。
pub fn sha256_hex(data: &[u8]) -> String {
    data_encoding::HEXLOWER.encode(&Sha256::digest(data))
}

/// 流式 SHA-256 累积器（分块喂入，不为大文件攒整份内存）。
///
/// 存在理由：`sha256_hex(&[u8])` 要求调用方先把全部字节读进内存，
/// 对「清单驱动的任意文件哈希」（plugin-registry 的 checksums.sha256）
/// 等于把文件大小变成内存占用。这里给出同一实现口径的分块版本。
///
/// 与 [`sha256_hex`] 输出等价（同一 RustCrypto sha2 0.10 + 同一 HEXLOWER 编码器）。
#[derive(Debug, Default)]
pub struct Sha256Stream {
    hasher: Sha256,
}

impl Sha256Stream {
    /// 新建空累积器。
    pub fn new() -> Self {
        Self {
            hasher: Sha256::new(),
        }
    }

    /// 喂入一段字节。
    pub fn update(&mut self, chunk: &[u8]) {
        self.hasher.update(chunk);
    }

    /// 收尾，返回 64 字符小写 hex。
    pub fn finish(self) -> String {
        data_encoding::HEXLOWER.encode(&self.hasher.finalize())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stream_matches_one_shot() {
        // 分块喂入与一次性哈希必须逐字节一致（多块 + 空块边界）。
        let data: Vec<u8> = (0..100_000u32).map(|i| (i % 251) as u8).collect();
        let one_shot = sha256_hex(&data);
        let mut s = Sha256Stream::new();
        for chunk in data.chunks(7777) {
            s.update(chunk);
        }
        s.update(b"");
        assert_eq!(s.finish(), one_shot);

        // 空输入与 sha256_hex(b"") 一致。
        assert_eq!(Sha256Stream::new().finish(), sha256_hex(b""));
    }

    #[test]
    fn fips_180_4_vectors() {
        // 与 tool-registry/src/hash.rs 历史测试向量锁定一致（迁移后行为不变）。
        assert_eq!(
            sha256_hex(b""),
            "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855"
        );
        assert_eq!(
            sha256_hex(b"abc"),
            "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
        );
        assert_eq!(
            sha256_hex(b"abcdbcdecdefdefgefghfghighijhijkijkljklmklmnlmnomnopnopq"),
            "248d6a61d20638b8e5c026930c3e6039a33ce45964ff2167f6ecedd419db06c1"
        );
    }

    #[test]
    fn long_input_matches_known_vector() {
        // 一百万个 'a'（期望值经 python3 hashlib.sha256 独立实证）。
        let data = vec![b'a'; 1_000_000];
        assert_eq!(
            sha256_hex(&data),
            "cdc76e5c9914fb9281a1c7e284d73e67f1809a48a497200e046d39ccc7112cd0"
        );
    }
}
