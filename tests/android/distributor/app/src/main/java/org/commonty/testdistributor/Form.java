package org.commonty.testdistributor;

import android.app.Activity;
import android.os.Bundle;
import android.text.InputType;
import android.util.Log;
import android.widget.Button;
import android.widget.EditText;
import android.widget.LinearLayout;

// Another app's sign-in, as they are: two fields that say nothing of
// themselves but their keyboards. What came into them is said in the log,
// where the test reads it (after.sh); made up, always
public class Form extends Activity {
    @Override
    protected void onCreate(Bundle saved) {
        super.onCreate(saved);
        EditText user = new EditText(this), password = new EditText(this);
        user.setHint("E-mail");
        user.setInputType(InputType.TYPE_CLASS_TEXT | InputType.TYPE_TEXT_VARIATION_EMAIL_ADDRESS);
        password.setHint("Password");
        password.setInputType(InputType.TYPE_CLASS_TEXT | InputType.TYPE_TEXT_VARIATION_PASSWORD);
        Button in = new Button(this);
        in.setText("Sign in");
        in.setOnClickListener(v -> {
            Log.i("TestForm", "signed in: " + user.getText() + " " + password.getText());
            finish();
        });
        LinearLayout all = new LinearLayout(this);
        all.setOrientation(LinearLayout.VERTICAL);
        all.setPadding(60, 300, 60, 60);
        // nothing has the focus until a field is touched
        all.setFocusableInTouchMode(true);
        all.addView(user);
        all.addView(password);
        all.addView(in);
        setContentView(all);
    }
}
