# Reonix — บันทึกการเปลี่ยนแปลง

เรียงงานล่าสุดไว้ด้านบน แต่ละหัวข้อเป็นการแก้ไขหนึ่งครั้ง แม้จะทำในวันเดียวกัน

## ยังไม่ออกเวอร์ชัน

### 2026-12-23 — เผยแพร่ผลวัดประสิทธิภาพ Trailhead ด้วย Reonix Lab

- เพิ่มกรณีศึกษาใน README และกราฟช่วงความเชื่อมั่นใน `benchmarks/trailhead/` พร้อมข้อมูลดิบ 156 ตัวอย่างและวิธีตรวจค่ามัธยฐาน เพื่อให้ผู้อ่านเห็นผลการแก้โค้ดจำลอง NPC ทั้งหกโหมด
- ตรวจข้อมูลกับผล Lab เดิมและรันตัวอย่าง Python แล้ว ค่ามัธยฐานและเปอร์เซ็นต์ตรงกันครบหกโหมด ตรวจลิงก์ไฟล์และโครงสร้าง SVG ผ่าน ผลครอบคลุมงาน CPU บน M1 Pro เท่านั้น ไม่ได้วัด FPS หรือรันทดสอบเกมซ้ำในงานเอกสารนี้

### 2026-12-21 — รวมเครื่องมือ Optimize สำหรับ AI Agent ผ่าน Terminal และ MCP

- เพิ่ม 15 เครื่องมือใน `crates/compiler-app/src/agent/advanced.rs` และ `scripts/agent_bridge.py` รวมเป็น 25 รายการที่ค้นพบได้ผ่าน `reonix agent tools` และ MCP ใช้ schema เดียวกัน ตรวจความพร้อม วิเคราะห์ ownership และข้อมูลจาก profiler เรียก bisect และจัดการเซสชันเก็บ stack ข้ามคำสั่งได้
- เพิ่ม workflow ใน `agent/performance.rs` เพื่อสแกน ทดสอบ วัด benchmark เทียบ baseline ตรวจงบ และจัดอันดับ CPU/heap จากสูตรเดียวกัน เพิ่มคู่มือใน `docs/agent-cli.md` สร้างแอปใหม่และติดตั้งสำเนา release ที่ `~/.local/bin/reonix` ทดสอบ CLI และ MCP จาก `/tmp` แล้ว
- `cargo test --locked --workspace` ผ่าน 120 ข้าม 8, `python3 -B scripts/test_advanced.py` ผ่าน 6, Clippy ทุก target แบบห้าม warning, fmt, git diff --check, bundle และ codesign --verify --strict ผ่าน ทดสอบจริงกับ trace ของ Xcode, probe, Git จำลอง 3 commit, microbenchmark, workflow พร้อม profile และกรณีเทสต์ล้มเหลวก่อนวัดเวลา ตรวจการหยุดตัวเก็บโดยโปรเซสเป้าหมายยังทำงานและการเก็บ 2 ช่วงแบบคงไว้ 1 ช่วงผ่าน MCP
- ข้อจำกัด เครื่องมือตรวจสภาพแวดล้อมไม่ยืนยันสิทธิ์เก็บข้อมูล ทดสอบตัวนับผ่านไฟล์จำลองบน macOS ยังไม่ได้รัน Linux perf สด การวิเคราะห์ ownership เป็นการประมาณภายในไฟล์เดียว การเก็บต่อเนื่องทดสอบระยะสั้นในเครื่อง และต้องติดตั้งสำเนา CLI ใหม่หลัง build รุ่นถัดไป

### 2026-12-21 — เพิ่มเครื่องมือวัดประสิทธิภาพขั้นสูงและค้นหา commit ที่ทำให้ช้าลง

- เพิ่ม `reonix advanced` และ [คู่มือ](docs/advanced.md) สำหรับรายงาน HTML/JSON จากตัวนับ perf, เหตุการณ์สลับ thread ของ Xcode, การเก็บ stack ต่อเนื่องแบบจำกัดประวัติ และการค้นหา regression ตาม first-parent ในสำเนา Git ชั่วคราว เพิ่ม `crates/reonix-probe` เพื่อวัด Tokio future, mutex และตำแหน่งฟิลด์จริงของ struct
- ปรับการประมาณพื้นที่ Rust ให้ติดตามการส่งค่าให้ฟังก์ชันในไฟล์เดียวกัน เพิ่มตัวอย่าง A/B สำหรับ C++17 และ Node.js รัน `scripts/optimize.py` ผ่านทั้งสองภาษาและทุกขนาด ตรวจตัวอย่าง Tokio, lock และ layout จาก JSONL จริง อ่านไฟล์ .trace จริงและเก็บตัวอย่างสอง thread สองช่วงบน macOS สำเร็จ
- `python3 -B scripts/test_advanced.py` ผ่าน 6 รายการ รวมการค้นหา commit ในประวัติจำลอง 5 commit โดยไม่เปลี่ยนงานค้าง `cargo test --locked --workspace` ผ่าน 119 รายการ ข้าม 8 รายการ ตรวจ rustfmt, Clippy ทุก target โดยห้าม warning, `git diff --check`, `sh scripts/bundle-macos.sh release` และ `codesign --verify --strict` ผ่าน
- ข้อจำกัด ตัวนับ cache/branch และ stack จาก Linux ทดสอบด้วยข้อมูลจำลอง ยังไม่ได้รัน perf บน Linux จริง macOS ต้องนำเข้าตัวนับที่มีชื่อกำกับ การวิเคราะห์ ownership ยังอิงไวยากรณ์ การเก็บต่อเนื่องทดสอบระยะสั้นในเครื่องเท่านั้น รายงานขั้นสูงเปิดผ่าน CLI และ HTML

### 2026-12-21 — วัด A/B ในโปรเซสและจัดอันดับจุดที่ควรปรับจากโปรไฟล์จริง

- เพิ่มตัวช่วย Rust และ Python ใน `benchmarks/micro.rs` และ `benchmarks/micro.py` ปรับจำนวนรอบอัตโนมัติ สลับลำดับ A/B ตรวจคำตอบ และแสดง ns/op, ค่ามัธยฐานของอัตราเร่งรายคู่ ช่วงความเชื่อมั่น 95% และเกณฑ์ `min_paired_speedup` ใน Performance Lab และรายงาน
- เพิ่มการจัดอันดับฟังก์ชันและปุ่มเปิดบรรทัดตามน้ำหนักของ CPU หรือ heap ใน Lab เพิ่ม `optimization_opportunities` สำหรับจับคู่ผลจากไฟล์ที่ตรงกัน และ `benchmark_history` สำหรับเทียบผลตาม Git HEAD ผ่าน CLI/MCP ปรับการประมาณพื้นที่ของ Rust สำหรับ collection ชั่วคราวและการวนสมาชิกของ slice ที่แบ่งด้วย chunks
- เพิ่ม [คู่มือ](docs/guide.md#optimize-a-workload) และ `scripts/optimize.py` รันทวนตัวอย่าง micro, micro-python, profile พร้อม `--profiles` และ performance ผ่านทุกเกณฑ์ แก้ recipe Python ให้ระบุสคริปต์ถัดจาก interpreter เพื่อให้ใช้ tracemalloc ได้ ตรวจการไม่จับคู่ไฟล์ที่เปลี่ยนและกรณีไม่ผ่านเกณฑ์คืนรหัส 2 ผ่าน
- `cargo test --locked --workspace` ผ่าน 116 รายการ ข้าม 8 รายการ รัน `live_lab_profile_arguments_environment_and_stdin` ที่ข้ามไว้แยกอีกครั้งผ่าน ตรวจ Clippy ทุก target โดยห้าม warning, rustfmt, `git diff --check`, `sh scripts/bundle-macos.sh release` และ `codesign --verify --strict` ผ่าน
- ข้อจำกัด การวิเคราะห์ Rust ใช้รูปแบบไวยากรณ์และยังไม่ติดตาม ownership ข้ามฟังก์ชัน การจัดอันดับต้องมีตำแหน่งซอร์สในโปรไฟล์ใหม่ ค่า RSS และตัวนับของ microbenchmark รวมทั้งคู่และช่วงปรับรอบ ทดสอบ UI แบบ headless ยังไม่ได้ตรวจหน้าต่างจริงหรือบันทึก Instruments ใหม่

### 2026-12-19 — เริ่มบันทึกการแก้ไขโปรเจกต์

- สร้าง `CHANGELOG.md` และเพิ่มลิงก์จาก [README](README.md) เพื่อให้เปิดดูประวัติได้จากหน้าแรกของโปรเจกต์
- เพิ่มแนวทางใน [AGENTS.md](AGENTS.md) ให้ผู้ช่วยบันทึกงานแต่ละครั้ง พร้อมผลตรวจสอบและข้อจำกัดที่ยังเหลือ
- ตรวจสอบลิงก์ไฟล์ในบันทึกและรูปแบบไฟล์ Markdown ที่แก้ไข

### 2026-12-19 — เพิ่มการวิเคราะห์ผลและตรวจเกณฑ์ใน Performance Lab

- **การวัดผล** เพิ่มช่วงความเชื่อมั่น 95% ของค่ามัธยฐาน, CV, การเปลี่ยนแปลงระหว่างครึ่งแรกกับครึ่งหลัง, ops/s และ ns/op กราฟเน้นรอบที่ผิดปกติและยังรวมทุกรอบในการคำนวณ
- **เกณฑ์ประสิทธิภาพ** กำหนดเพดาน Median, P95, Peak RSS และ CV รวมถึงขั้นต่ำของ throughput ได้ แสดงผลแยกตามขนาดข้อมูล ดู [ตัวอย่าง Recipe](benchmarks/performance.json)
- **การเทียบกับ Baseline** ใช้ช่วงความเชื่อมั่นของผลต่างเพื่อตัดสินว่าเวลาหรือ Median RSS แย่ลงเกินเกณฑ์หรือไม่ เพิ่มสถานะ Inconclusive เมื่อหลักฐานไม่พอ ค่า IPC ที่ลดลงเพียงอย่างเดียวจะไม่ทำให้การตรวจล้มเหลว
- **รายงานและระบบอัตโนมัติ** เพิ่มปุ่ม Copy summary และไฟล์ `summary.md` สำหรับผลใหม่ เพิ่มคำสั่ง `reonix check CURRENT [BASELINE]` และส่งผลวิเคราะห์เพิ่มเติมผ่าน MCP ดู [คู่มือ Lab](docs/guide.md#performance-budgets-and-measurement-quality) และ [คู่มือ CLI](docs/agent-cli.md#automated-performance-checks)
- **ผลตรวจสอบ** ทดสอบทั้ง workspace ผ่าน 112 รายการ ข้าม 8 รายการ ไม่มีรายการล้มเหลว ผ่าน Clippy, rustfmt และ Release build ตัวอย่าง Python ผ่าน 12 เกณฑ์จาก 3 ขนาดข้อมูล
- **ข้อจำกัด** เวลายังรวมการเริ่ม process ค่า ns/op จึงเป็นค่าเฉลี่ยต่อหน่วยงาน การเทียบช่วงความเชื่อมั่นต้องมีอย่างน้อย 7 รอบต่อชุด
