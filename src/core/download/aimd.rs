// Copyright (C) 2026 choked-up-now
// SPDX-License-Identifier: AGPL-3.0-only

/// 一个控制周期内认为「带宽充足、可尝试加并发」的字节数阈值。
/// 100 KiB / 2s；两个引擎共用同一判据。
pub const SPEED_STEP: u64 = 1024 * 100;

/// 出现错误后暂停加性增的控制周期数。
pub const ERROR_COOLDOWN: usize = 3;

/// AIMD 决策（纯函数，便于单测）。
///
/// - 本周期有失败：乘性减（减半，下限 1），并重设 cooldown；
/// - 冷却期：只递减 cooldown，目标不变；
/// - 否则速度达到阈值且未达上限：加性增 1。
///
/// 两个引擎共用这一份决策：带宽充足且无错误时探增并发，
/// 出现失败则乘性减并进入冷却；速度偏低时保持当前并发。
pub fn adjust_target(
    current: usize,
    max: usize,
    speed: u64,
    errors: usize,
    cooldown: &mut usize,
) -> usize {
    let current = current.max(1);
    let max = max.max(1);
    if errors > 0 {
        *cooldown = ERROR_COOLDOWN;
        (current / 2).max(1)
    } else if *cooldown > 0 {
        *cooldown -= 1;
        current
    } else if speed >= SPEED_STEP && current < max {
        (current + 1).min(max)
    } else {
        current
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn errors_halve_target_and_reset_cooldown() {
        let mut cd = 0;
        assert_eq!(adjust_target(8, 32, 0, 2, &mut cd), 4);
        assert_eq!(cd, ERROR_COOLDOWN);
    }

    #[test]
    fn errors_override_existing_cooldown() {
        let mut cd = 2;
        assert_eq!(adjust_target(8, 32, 0, 1, &mut cd), 4);
        assert_eq!(cd, ERROR_COOLDOWN);
    }

    #[test]
    fn cooldown_only_decrements_target_unchanged() {
        let mut cd = 2;
        assert_eq!(adjust_target(4, 32, 0, 0, &mut cd), 4);
        assert_eq!(cd, 1);
    }

    /// 期望：冷却期结束后，仍要速度充足才允许加性增。
    #[test]
    fn cooldown_expires_before_additive_increase() {
        let mut cd = 1;
        assert_eq!(adjust_target(4, 8, SPEED_STEP * 2, 0, &mut cd), 4);
        assert_eq!(cd, 0);
        assert_eq!(adjust_target(4, 8, SPEED_STEP * 2, 0, &mut cd), 5);
    }

    /// 期望：带宽充足（达到阈值）且未达上限时，主动增加并发。
    #[test]
    fn high_speed_increases_target() {
        let mut cd = 0;
        assert_eq!(adjust_target(4, 8, SPEED_STEP, 0, &mut cd), 5);
        assert_eq!(adjust_target(4, 8, SPEED_STEP * 10, 0, &mut cd), 5);
    }

    /// 期望：速度偏低时保持当前并发，不再「越慢越加」。
    #[test]
    fn low_speed_keeps_target() {
        let mut cd = 0;
        assert_eq!(adjust_target(4, 8, 0, 0, &mut cd), 4);
        assert_eq!(adjust_target(4, 8, SPEED_STEP - 1, 0, &mut cd), 4);
    }

    #[test]
    fn never_exceeds_max() {
        let mut cd = 0;
        assert_eq!(adjust_target(8, 8, SPEED_STEP * 2, 0, &mut cd), 8);
        assert_eq!(
            adjust_target(9, 4, SPEED_STEP * 2, 0, &mut cd),
            9,
            "已达上限时不主动降低"
        );
    }

    #[test]
    fn halving_floor_is_one() {
        let mut cd = 0;
        assert_eq!(adjust_target(1, 32, 0, 1, &mut cd), 1);
    }

    #[test]
    fn degenerate_inputs_are_clamped() {
        let mut cd = 0;
        assert_eq!(adjust_target(0, 0, SPEED_STEP * 2, 0, &mut cd), 1);
        assert_eq!(adjust_target(0, 0, 0, 1, &mut cd), 1);
    }
}
