(defun t-rep (n / i) (setq i 0) (repeat n (setq i (+ i 1))) i)
(defun t-if (a) (if a 'yes 'no))
(defun t-cmp (a b) (list (< a b) (> a b) (<= a b) (>= a b) (+ a b) (- a b) (* a b) (/ a b)))
