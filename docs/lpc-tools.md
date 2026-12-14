# Công cụ LISP / VBA / .NET của LPC trong UbotCAD

Góp ý #3 (phần LISP), #11, #12 của `check-ubotcad` (xem [ubotcad-v6-5-g0-audit.md](ubotcad-v6-5-g0-audit.md)).
Tệp nguồn do LPC gửi (`Downloads\Tài liệu bổ xung ubotcad`), chỉ đọc, không đưa vào repo:

| Bộ | Tệp | Dạng |
|---|---|---|
| Thay hộp UBOT | `TUB.lsp`, `TUB.dvb`, `TEMPLATE THAY UBOT.dwg` | LISP gọi VBA |
| Thống kê khối lượng thép | `TKTHEP.lsp`, `TKTHEP.dvb`, `TEMPLATE TKKL.dwg` | LISP gọi VBA |
| 0LPC | `0LPC.VLX` | AutoLISP đã biên dịch, bảo vệ |
| StructuralApps | `20190321.NETforLPC` (PRS, SHT, TD, TK, VC, VD `.dll`, `Setup\0.HUONGDAN.pdf`, `StructuralApps.cuix`, 5 DWG mẫu) | .NET cho AutoCAD 2012–2017 |
| ISO A3 | `FILE GOC A3.dwg`, `Khung ten A3.dwg` | Bản vẽ gốc |

Nguyên tắc: UbotCAD không chạy VBA, FAS/VLX hay .NET/ARX. Không giải mã FAS, không dịch ngược IL. Chỉ đọc
mã VBA (dạng văn bản trong `.dvb`), tên lệnh trong metadata .NET, hướng dẫn và menu, rồi viết lại theo
nghiệp vụ.

## VBARUN / -VBARUN

`TUB.lsp` và `TKTHEP.lsp` chỉ là vỏ: `(defun c:tub12 () (command "_-vbarun" "tub12"))`. UbotCAD có
lệnh `VBARUN` (`-VBARUN`, Tools ▸ Macro ▸ Macros…), `crates/engine/src/cmd/vbarun.rs`. Lệnh hỏi tên
macro; macro LPC đã viết lại thì chạy, macro khác báo
`VBA_UNSUPPORTED: UbotCAD không chạy VBA; macro X chưa được hỗ trợ` (giao diện tiếng Việt; chuỗi gốc
tiếng Anh trong engine, bản dịch ở `ui-egui/src/i18n/vi.tsv`) và kết thúc. Tên có thể kèm
`TUB.dvb!ThisDrawing.`. Mỗi lần chạy là một bước Undo.

Dùng như AutoCAD: APPLOAD `TUB.lsp` hoặc `TKTHEP.lsp` (không cần `.dvb`), gõ `TUB12`, `TKTHEP`… Hoặc
gõ thẳng `-VBARUN` ↵ `tub12`. JSON:
`vbarun {macro, handles?, at?}` (`at` là điểm chèn bảng của TKTHEP/SLD).

| Macro | Việc làm | Hỏi |
|---|---|---|
| `TUB12` `TUB21` `TUB13` `TUB31` `TUB23` `TUB32` `TUB14` `TUB41` `TUB24` `TUB42` `TUB34` `TUB43` | Mỗi block `UB-x` được chọn thành `UB-y`, cùng điểm chèn, tỉ lệ 1, góc 0 | Chọn đối tượng |
| `TKTHEP` | Gom block thép `tkt1`…`tkt12`, `luoi/thang/am/moctrai/tron/dai-ntluyen` theo đường kính `DK` (lệch < 0,01 là một), cộng chiều dài `TONGCD`/`TCD` và khối lượng `KL`/`TKL`, xếp theo đường kính tăng dần. Chèn `tkkhoiluong` tại điểm, mỗi đường kính một `tkkhoiluong1` (DK, STT, TONGCD, KL) cách nhau 1000 xuống dưới, cuối là `txh_bangtonghopkl` với KL = Round(tổng/1000, 2) | Chọn đối tượng, điểm chèn |
| `SLD` | Bảng dầm từ nhãn dầm `11B`: gom theo `TENDAM` + `TIETDIENDAM`, chèn `tkt_title_dam` rồi mỗi dầm một `tkdam` (TEN, CHIEUDAI, SOLUONG = số nhãn, KIEU = tiết diện) | Chọn đối tượng, điểm chèn |

Block bảng (`tkkhoiluong*`, `txh_bangtonghopkl`, `tkdam`, `tkt_title_dam`) và `UB-1`…`UB-4` phải có
sẵn trong bản vẽ, như VBA. Thiếu thì lệnh báo tên block và không đổi gì.

### Khác với VBA gốc (giữ kết quả đúng nghiệp vụ)

| VBA gốc | UbotCAD |
|---|---|
| TUB xoá hộp rồi mới chèn; nếu thiếu block đích thì hộp mất | Kiểm block đích trước, thiếu thì không đổi gì |
| TUB chèn lại vào Model trên lớp hiện hành; hộp trên lớp khoá vẫn được chèn thêm (xoá lỗi, bị bỏ qua) nên thành hai hộp | Đổi tại chỗ: giữ lớp, màu, không gian, handle; hộp trên lớp khoá bỏ qua và báo số lượng |
| `TUB.lsp` có `c:tub34` nhưng `TUB.dvb` không có macro `TUB34` (AutoCAD báo không tìm thấy) | `TUB34` = UB-3 → UB-4 |
| `RUB` dở dang, không lệnh nào gọi | Không làm |
| TUB bỏ qua block không đúng tên (mảng/block rải hộp `*U…`), không báo | Như VBA (ghi chú trong template: "không sử dụng được cho block rải hộp"), có báo số đối tượng bỏ qua |
| TKTHEP: giá trị không phải số (hoặc rỗng) thành 0 im lặng | Vẫn tính 0, báo số giá trị không phải số; DK dạng `%%c16`, `Ø16` được đọc là 16 |
| TKTHEP: tối đa 20 đường kính, 1000 block (vượt thì lỗi tràn mảng) | Tới 10 000 đường kính, 100 000 block |
| TKTHEP không chọn gì vẫn chèn bảng một dòng rỗng | Báo không có block thép, không chèn |
| SLD: CHIEUDAI lấy theo chỉ số nhãn chứ không theo nhóm; SOLUONG, KIEU luôn rỗng; `txh_bangtonghopkl` luôn 0 | CHIEUDAI của nhãn đầu nhóm, SOLUONG = số nhãn cùng tên + tiết diện, KIEU = tiết diện; không chèn dòng tổng |
| Số in bằng `CStr` (15 chữ số), làm tròn kiểu VB (`Round` = làm tròn về chẵn) | Như VBA |

### Đã kiểm

- `cargo test -p cadcraft-engine --test lpc_vbarun` (6 test: TUB12 chạy qua vỏ LISP đúng như
  `TUB.lsp`, một bước Undo, Undo trả lại bản vẽ; TUB34 + JSON + thiếu block đích; macro lạ; TKTHEP
  qua vỏ LISP, gộp DK 6 và 6,004, bỏ `tkt0`, vị trí dòng; thiếu block bảng; SLD) và
  `cargo test -p cadcraft-engine --lib vbarun` (tên macro, đọc/in số kiểu VB).
- Trên bản sao `TEMPLATE TKKL.dwg` (chọn hết 18 block thép trong template, kèm cả `tkt0`, khung,
  tiêu đề để thấy chúng bị lọc). Tính tay từ thuộc tính theo đúng VBA:

  | DK | TONGCD | KL |
  |---|---|---|
  | 6 | 0,92 + 1,12 + 0 = 2,04 | 0,20 + 0,25 + 0 = 0,45 |
  | 10 | 1,14 | 0,70 |
  | 16 | 2 + 6 + 4 + 2,44 + 8,44 + 6,72 + 10 + 10 + 4 + 6 + 6 + 8 = 73,6 | 116,16 |
  | 18 | 2,00 + 1,30 = 3,3 | 1000 + 2,60 = 1002,6 |
  | Tổng | | Round(1119,91 / 1000, 2) = 1,12 |

  UbotCAD ra đúng các số này (`6/2.04/0.45`, `10/1.14/0.7`, `16/73.6/116.16`, `18/3.3/1002.6`,
  tổng `1.12`). Lưu ý dữ liệu mẫu: `thang-ntluyen` trong template có `TKL = 1000` với 2 m thép
  Ø18 (đúng ra ≈ 4,0 kg), nên tổng mẫu bị đội lên; đây là số trong template, không phải lỗi lệnh.
- Trên bản sao `TEMPLATE THAY UBOT.dwg`: TUB23 chọn cả 8 đối tượng → 1 hộp UB-2 thành UB-3, 7 bỏ qua
  (4 mảng `*U8/10/12/14`, `UB-S24`, UB-3, UB-4); TUB41 → UB-4 thành UB-1; lớp `UBOT` giữ nguyên.
- Trên bản sao `FILE GOC A3.dwg`: SLD với 18 nhãn `11B` → 16 dòng (`D1.7`, `D1.15` mỗi tên 2 nhãn).
  `CHIEUDAIDOAN` trong bản vẽ đều rỗng nên cột CHIEUDAI rỗng.

## Kiểm kê 0LPC.VLX

`0LPC.VLX` là thư viện `VRTLIB-1` gồm 28 mô-đun FAS4 có bảo vệ (`:protected T`). Chỉ đọc được tên mô-đun
trong danh sách nạp; tên lệnh `c:…` nằm trong phần đã mã hoá nên không liệt kê được (không giải mã).
APPLOAD trong UbotCAD từ chối tệp này với `LISP_UNSUPPORTED_COMPILED`.

`Lam khung ten`, `Ve thep mat cat dam`, `Ve thep mat cat doc`, `Ve thep mat cat ngang`,
`Ve thep san chay suot`, `Mat cat mong bang`, `Mat cat mong coc`, `Mat cat mong don`, `Lanhto`,
`Danh ten cot`, `Danh ten dam tren mat bang ket cau`, `Ve he truc`, `phantichsohieublock4a1`,
`vd1_vedaudam`, `vd2_vedoangiua`, `vd3_vedaudoantieptheo`, `vecatdam`, `vecatdoan`,
`Ve trac doc cot`, `Ve hinh`, `Thong ke thep`, `Thong ke thep HAAI`, `Sua hinh`, `Lenh khac`,
`Ho tro`, `Hang loat`, `Chuyen duong dan`, `Chuong trinh con`.

## Kiểm kê StructuralApps (.NET)

Tên lệnh đọc từ thuộc tính `CommandMethod` (System.Reflection.Metadata), mô tả từ `StructuralApps.cuix`
và `0.HUONGDAN.pdf`. Ứng dụng: NETLOAD `Setup_CAD13later.dll` → `SAYHELLO` cài menu; `DemandLoad13.dll`
nạp từng app (`VDLOAD`, `TKLOAD`, `SHTLOAD`, `PRSLOAD`, `TDLOAD`, `VCLOAD`, `NETLOADALL`). Chỉ kiểm trên
AutoCAD 2012/2014/2017 64-bit. Các DLL kiểm phiên bản qua `HKCU\STTS` và trang
`sites.google.com/a/lpc.vn/structure-tools`.

| DLL | Lệnh | Chức năng (menu) | DWG mẫu |
|---|---|---|---|
| VD | `VD`, `MCN`, `VMC` | Vẽ mặt cắt dọc dầm, cắt mặt cắt ngang, vẽ mặt cắt ngang | Beam template.dwg |
| TK | `TKD`, `TKMC`, `TKS`, `TKTC`, `HTC`, `TKT`, `SS` | Thống kê dầm (MC dọc / MC ngang), thống kê thép sàn, thống kê thép cột, hoàn thiện cột, thống kê ghi chú thép; `SS` không có trong menu | Beam/Column/Slab template.dwg |
| SHT | `SHT`, `SHTT`, `RTS` | Đánh số hiệu thép sàn tự động / theo thứ tự chọn, **rải thép sàn** | Slab template.dwg |
| VC | `VC` | Vẽ cột | Column template.dwg |
| TD | `TD`, `TDT` | Pick toạ độ cọc (TDC, chỉ AutoCAD ≤ 2012, không nằm trong bộ cài) | Pile template.dwg |
| PRS | `PRS` | Prokon support | Prokon support.dwg |

`StructuralApps.cuix` còn menu `TktNET` (`TKT`, `TKCM`, `ReTKT`, `MB`, `NT`, `THT`, `THKL`, `BTH`,
`OPTIONTKT`) nạp `tktNET.vlx`/`tktNET.cuix`, hai tệp này không có trong bộ gửi.

Trong UbotCAD các app viết lại sẵn bên trong (`crates/engine/src/cmd/netlpc`); NETLOAD nhận đúng các tệp
của bộ LPC, bản `CAD13_later` lẫn `CAD12_previous`:

- CUILOAD `StructuralApps.cuix` → mở `Column template.dwg` và chọn Cột/Vách → Vẽ cột VC. Các lệnh LPC tích hợp có nút trong nhóm STRUCTURALAPPS dùng được khi nhóm đang nạp. Không chạy DLL bên ngoài. Lệnh LISP trùng tên vẫn được ưu tiên nếu chưa NETLOAD. CUIUNLOAD gỡ liên kết tạm, giữ công cụ đã nạp riêng.
- NETLOAD thẳng `VD.dll`, `TK.dll`… (hộp chọn tệp như "Choose .NET Assembly" của AutoCAD) → có lệnh của app.
- Theo hướng dẫn: NETLOAD `Setup_CAD13later.dll` (hoặc `Setup_CAD12previous.dll`) → `SAYHELLO` → menu
  `StructuralApps` lên thanh menu (LoadApps / Dầm / Cột/Vách / Sàn / Khác / About, nhãn như `.cuix`) và
  được nhớ cho lần mở UbotCAD sau (thay registry `RegisterMyApp`); `SAYBYE` gỡ. NETLOAD thẳng
  `DemandLoad13.dll` cũng được (mục I.4 của hướng dẫn). `VDLOAD`, `TKLOAD`… không cần tệp DLL cạnh đó.

## Khả năng làm trong UbotCAD

| Nhu cầu | Có trong bộ LPC | Đã có trong UbotCAD | Làm lại | Ước lượng | Cần thêm |
|---|---|---|---|---|---|
| Thống kê thép | TKTHEP.dvb; VLX `Thong ke thep`, `Thong ke thep HAAI`; .NET `TKT`/`TKD`/`TKMC`/`TKS`/`TKTC`; block `tkt0`…`tkt12`, `*-ntluyen` | **TKTHEP** (bảng tổng hợp theo đường kính, xem trên) | Sinh dòng `tkt*` từ ghi chú thép trên bản vẽ (TK.dll lọc lớp REBAR/BEAM/SECTION/DIM/STORY) | Lớn (2–3 tuần) | Quy ước ghi chú thép (block/lớp, cách tính chiều dài, nối, móc), 1 bản vẽ dầm + bảng thống kê đúng làm mẫu |
| Cắt chân dim | Không thấy trong tên lệnh .NET, menu, tên mô-đun VLX (có thể trong `Lenh khac`/`Ho tro` của VLX, không đọc được) | DIMSTYLE có đường gióng cố định (DIMFXLON/DIMFXL), DIMEDIT | Lệnh đưa gốc đường gióng của các dim đã chọn về một đường/khoảng cách | Nhỏ (2–3 ngày) | Mô tả thao tác (cắt về một đường chọn? về chiều dài cố định?), DWG trước/sau |
| Làm danh mục | VLX `Lam khung ten`; khung tên `Khungten` (KYHIEU, TENBANVE1/2, LANPHATHANH) trong FILE GOC A3 | `DATAEXTRACTION {blocks: "Khungten", tags: "KYHIEU,TENBANVE1,TENBANVE2,LANPHATHANH", at}` đã chèn được bảng | Lệnh danh mục bản vẽ: STT, ký hiệu, tên (ghép 2 dòng), lần phát hành, sắp theo ký hiệu | Nhỏ (2–3 ngày) | Mẫu bảng danh mục của LPC; quy tắc khi trùng ký hiệu (FILE GOC A3 có `KC-01` ×3, `KC-02` ×4, 10 khung chỉ `KC-`) |
| Rải thép sàn | .NET `RTS`, `SHT`, `SHTT`; VLX `Ve thep san chay suot`; block `ST-2Lop`, `ST-Duong`, `ST-DuongG`, `ST-Am`, `ST-AmM`, `ST-SH1`, `ST-SH2`, lớp `ST-Slab/Drop/Beam/Open` | Không | Rải thép theo biên ô sàn, đánh số hiệu | Lớn (3–4 tuần) | Quy tắc rải (khoảng cách, neo, nối, lớp trên/dưới), LISP anh Văn, Slab template.dwg + bản vẽ đã rải đúng |
| Rải thép gia cường | VD.dll có kiểm "gia cường gối/nhịp vượt 50% thép chạy dọc" (dầm); thép gia cường sàn không có trong bộ | Không | Thép gia cường lỗ mở/mũ cột theo vùng chọn | Vừa–lớn (2–3 tuần) | LISP anh Văn hoặc quy tắc; FILE GOC A3 có các tờ "MẶT BẰNG THÉP GIA CƯỜNG", "THÉP MŨ CỘT" làm mẫu kết quả |

## UbotCAD 0.10.65 — menu ngoài và bảng Excel

- CUILOAD nhận lời gọi đơn dạng `(command "rccdraw")`. Chỉ bấm nút mới tra cứu lệnh đã đăng ký. Không chạy mã LISP trong file CUIX, không thay thế RCC bằng VC. Nếu thiếu lệnh, xem EXT_COMMAND_MISSING trên dòng lệnh. Cần bộ mở rộng phù hợp để thực hiện nghiệp vụ.
- Dán bằng Ctrl+V và chọn bảng giữ định dạng. Nếu đã chọn kiểu block, dùng PASTESPEC để đổi lại trước khi dán. Ô chưa tô màu dùng nền trắng, viền thiếu dùng lưới xám. Nhấp đúp trong ô để sửa, Enter để lưu, Esc để hủy. Ô gộp dùng ô đầu. Bảng CAD không yêu cầu Excel và không đồng bộ ngược với tệp nguồn.
