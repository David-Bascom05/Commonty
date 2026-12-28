package org.commonty.testdistributor;

import android.app.Activity;
import android.os.Bundle;
import android.text.InputFilter;
import android.text.InputType;
import android.util.Log;
import android.widget.Button;
import android.widget.EditText;
import android.widget.LinearLayout;

// The screen after a sign-in: a one-time code in six boxes. What came into
// them is said in the log, where the test reads it (after.sh)
public class Code extends Activity {
    @Override
    protected void onCreate(Bundle saved) {
        super.onCreate(saved);
        LinearLayout all = new LinearLayout(this), row = new LinearLayout(this);
        all.setOrientation(LinearLayout.VERTICAL);
        all.setPadding(60, 300, 60, 60);
        // nothing has the focus until a box is touched
        all.setFocusableInTouchMode(true);
        EditText[] boxes = new EditText[6];
        for (int i = 0; i < boxes.length; i++) {
            boxes[i] = new EditText(this);
            boxes[i].setInputType(InputType.TYPE_CLASS_NUMBER);
            boxes[i].setFilters(new InputFilter[] { new InputFilter.LengthFilter(1) });
            row.addView(boxes[i], new LinearLayout.LayoutParams(0, LinearLayout.LayoutParams.WRAP_CONTENT, 1));
        }
        Button in = new Button(this);
        in.setText("Go on");
        in.setOnClickListener(v -> {
            StringBuilder code = new StringBuilder();
            for (EditText b : boxes) code.append(b.getText());
            Log.i("TestForm", "code: " + code);
        });
        all.addView(row);
        all.addView(in);
        setContentView(all);
    }
}
