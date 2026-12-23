# اختبار Phase 3 على الجهاز (مرة واحدة)

التطبيق بيقرا ويكتب نفس إعدادات التطبيق القديم. ابدأ بخطوة الـ backup.

## التثبيت
- محتاج Ubuntu 24.04 أو Linux Mint 22 (أو أحدث).
- `sudo apt install ./DevPilot_0.6.0-alpha.10_amd64.deb`
- افتح DevPilot كمستخدم عادي، مش بـ sudo.
- للمسح بعد الاختبار: `sudo apt remove dev-pilot`

## بالترتيب
- [ ] **1. Backup & Migration** ← Create backup now: يظهر backup جديد في القائمة.
- [ ] **2. Environment** ← Update لـ package عنده تحديث (أو Install لـ `tree`): تظهر نافذة الباسورد، والـ task تنجح، والحالة تتغير. جرّب كمان مرة واقفل نافذة الباسورد: لازم رسالة إن الصلاحية اتلغت.
- [ ] **3. Databases** (اختياري، بيثبّت server فعلي) ← Install لـ Redis ثم Stop و Start ثم Create account.
- [ ] **4. Git & SSH** ← Add profile تجريبي (SSH) ← Generate SSH key: يفتح terminal ويسأل على passphrase. بعدها Refresh ← Copy public key و Open key settings و Add to ssh-agent و Test in terminal.
- [ ] **5. Projects** ← New workspace ← Assign Git profile ← ارجع Git & SSH واضغط Write Git & SSH config. تأكد إن باقي `~/.gitconfig` و `~/.ssh/config` زي ما هو.
- [ ] **6. Projects** ← على repo تجريبي: Apply identity to repo، وبعدين `git config user.email` جوه الـ repo.
- [ ] **7. Profile من نوع HTTPS** ← Sign in with GitHub CLI: المتصفح يفتح والحالة تبقى Signed in.
- [ ] **8. AI Agents** ← Open in terminal لـ agent متثبت (و Install لواحد لو محتاجه).
- [ ] **9. Toolkit** ← Update لأداة متثبتة، Set up لـ RTK، Add to OpenCode لـ Serena، وتقرير Daily.
- [ ] **10. Backup & Migration** ← Export bundle (من غير projects) ← Import bundle لنفس الملف: يعرض preview، وبعد Restore الإعدادات والـ tokens تفضل زي ما هي.
- [ ] **11. Backup & Migration** ← Delete لـ backup قديم.
- [ ] **12.** امسح الـ profile والـ workspace التجريبيين (Remove و Unregister)، واضغط Write Git & SSH config تاني.

## لو حاجة فشلت
ابعت رقم الخطوة ونص الرسالة، ولو فيه task ابعت الـ log من Activity.

## فروق معروفة عن التطبيق القديم
- مبيشغّلش `ssh-agent` بنفسه.
- اختصار سطح المكتب بييجي من الـ `.deb` بس.
- الـ import مبيرجّعش في الـ home غير الملفات اللي في فورمات الـ bundle.
