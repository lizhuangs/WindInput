#include "windows_session.h"

#include <cassert>

using voice::Phase;
using voice::Session;

// 只有完整录音周期、文本稳定、结束组字和用户确认都成立时才交付一次。
void test_confirm_once() {
    Session s;
    s.sample(100, false, false, true, true);
    assert(!s.confirm());
    s.sample(200, true, false, false, false);
    s.changed(250);
    s.sample(300, false, false, true, false);
    s.sample(1100, false, false, true, false);
    assert(!s.confirm());
    s.sample(1200, false, true, true, true);
    assert(!s.confirm());
    s.sample(1300, false, false, true, true);
    assert(s.phase == Phase::Review);
    s.changed(1400);
    assert(!s.confirm());
    s.sample(2199, false, false, true, true);
    assert(!s.confirm());
    s.sample(2200, false, false, true, true);
    assert(s.confirm());
    s.sample(2300, true, false, true, true);
    assert(!s.confirm());
}

// 允许先停录再到达文本。长时间无文本则丢弃迟到结果。
void test_late_text() {
    Session s;
    s.sample(10, true, false, false, false);
    s.sample(20, false, false, false, true);
    s.sample(1000, false, false, false, true);
    assert(s.phase == Phase::Waiting);
    Session timed_out = s;
    s.changed(1100);
    s.sample(2000, false, false, true, true);
    assert(s.confirm());
    timed_out.sample(15020, false, false, false, true);
    timed_out.changed(16000);
    timed_out.sample(18000, false, false, true, true);
    assert(timed_out.phase == Phase::Failed && !timed_out.confirm());
}

// 确认前再次开始采音时，不能把两次录音的内容混在一起。
void test_restarted() {
    Session s;
    s.sample(10, true, false, true, false);
    s.sample(20, false, false, true, true);
    s.sample(1000, false, false, true, true);
    s.sample(1100, true, false, true, true);
    assert(s.phase == Phase::Failed && !s.confirm());
}

// 未按键出现的采音和松键后持续采音都不能视作成功。
void test_unrelated_or_stuck_capture() {
    Session other;
    other.sample(10, true, false, false, true);
    assert(other.phase == Phase::Failed);
    Session stuck;
    stuck.sample(0, true, false, false, false);
    stuck.sample(100, true, false, true, true);
    stuck.sample(10100, true, false, true, true);
    assert(stuck.phase == Phase::Failed && !stuck.confirm());
}

// 自动交付需二次稳定；延迟修订应重置等待时间。
void test_auto_delivery() {
    Session s;
    s.sample(0, true, true, false, false);
    s.sample(100, false, false, true, true);
    s.sample(900, false, false, true, true);
    assert(!s.auto_ready(1699));
    s.changed(1699);
    s.sample(2500, false, false, true, true);
    assert(!s.auto_ready(3299));
    s.sample(3300, false, false, true, true);
    assert(s.auto_ready(3300) && s.confirm());
    assert(!s.auto_ready(3400));
}

int main() {
    test_confirm_once();
    test_late_text();
    test_restarted();
    test_unrelated_or_stuck_capture();
    test_auto_delivery();
}
