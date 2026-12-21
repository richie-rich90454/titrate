<#
.SYNOPSIS
    Generate docs/sklearn-coverage.json from lib/tt/ml sources.

.DESCRIPTION
    Inventories every public class, top-level function, and public method in
    lib/tt/ml/*.tr (test hooks such as run_all_* and test_* are excluded), then
    compares a curated scikit-learn reference list against that inventory.

    Status is verified against the source scan: an entry marked implemented or
    partial is downgraded to missing when its Titrate target is not declared.
    "partial" means the Titrate API covers the core behaviour but not the full
    scikit-learn contract; the reason records what is absent.

    The report is a coverage inventory, not evidence of numerical parity or
    backend parity.

.EXAMPLE
    pwsh scripts/gen-ml-coverage.ps1
#>
[CmdletBinding()]
param(
    [string]$OutputPath = ""
)

$ErrorActionPreference = "Stop"

$workspaceRoot = Split-Path -Parent $PSScriptRoot
$mlRoot = Join-Path $workspaceRoot "lib/tt/ml"
if ($OutputPath -eq "") {
    $OutputPath = Join-Path $workspaceRoot "docs/sklearn-coverage.json"
}

if (-not (Test-Path -LiteralPath $mlRoot -PathType Container)) {
    throw "ML source root not found: $mlRoot"
}

# ---------------------------------------------------------------------------
# 1. Inventory: public declarations in lib/tt/ml.
# ---------------------------------------------------------------------------
$inventory = [System.Collections.Generic.List[object]]::new()
$files = Get-ChildItem -LiteralPath $mlRoot -Filter *.tr | Sort-Object Name

foreach ($file in $files) {
    $relative = "lib/tt/ml/$($file.Name)"
    $module = $file.BaseName
    $className = $null
    $lineNo = 0
    foreach ($line in Get-Content -LiteralPath $file.FullName) {
        $lineNo++
        if ($line -match '^public class (\w+)') {
            $className = $matches[1]
            $inventory.Add([ordered]@{
                name = $className
                kind = "class"
                file = $relative
                line = $lineNo
            })
            continue
        }
        if ($line -match '^public fn (\w+)') {
            $fn = $matches[1]
            if ($fn -notmatch '^(run_all_|test_)') {
                $inventory.Add([ordered]@{
                    name = "$module.$fn"
                    kind = "function"
                    file = $relative
                    line = $lineNo
                })
            }
            continue
        }
        if ($className -ne $null -and $line -match '^\s+public fn (\w+)') {
            $fn = $matches[1]
            if ($fn -notmatch '^(run_all_|test_)') {
                $inventory.Add([ordered]@{
                    name = "$className.$fn"
                    kind = "method"
                    file = $relative
                    line = $lineNo
                })
            }
        }
    }
}

$byName = @{}
foreach ($item in $inventory) {
    $byName[$item.name] = $item
}

# ---------------------------------------------------------------------------
# 2. Curated scikit-learn reference list.
#    Only APIs that were actually compared are listed.
# ---------------------------------------------------------------------------
$reference = @(
    # Estimators / classifiers / regressors
    @{ name = "LinearRegression"; category = "estimator"; target = "LinearRegression"; status = "partial"; reason = "closed-form fit and predict only; no regularization, score, or sample weights" }
    @{ name = "Ridge"; category = "estimator"; target = ""; status = "missing"; reason = "L2-regularized regression solver is absent (regularization helpers exist, but no Ridge estimator)" }
    @{ name = "Lasso"; category = "estimator"; target = ""; status = "missing"; reason = "L1-regularized regression solver is absent" }
    @{ name = "LogisticRegression"; category = "estimator"; target = "LogisticRegression"; status = "partial"; reason = "binary classification with batch gradient descent; no multinomial, regularization options, or predict_proba" }
    @{ name = "KMeans"; category = "estimator"; target = "KMeans"; status = "partial"; reason = "Lloyd iterations with deterministic initial centroids; no k-means++ or n_init" }
    @{ name = "PCA"; category = "estimator"; target = "PCA"; status = "partial"; reason = "power-iteration components and explained variance; no whitening or inverse_transform" }
    @{ name = "DecisionTreeClassifier"; category = "estimator"; target = "DecisionTree"; status = "partial"; reason = "classification with Gini impurity; no entropy, pruning, or regression trees" }
    @{ name = "RandomForestClassifier"; category = "estimator"; target = "RandomForest"; status = "partial"; reason = "bagged decision trees with feature subsampling; classification only" }
    @{ name = "KNeighborsClassifier"; category = "estimator"; target = "KnnExt"; status = "partial"; reason = "Euclidean distance and majority vote; no distance weights or regression mode" }
    @{ name = "GaussianNB"; category = "estimator"; target = "NaiveBayes"; status = "partial"; reason = "Gaussian likelihood; no priors argument or other likelihoods" }
    @{ name = "LinearDiscriminantAnalysis"; category = "estimator"; target = "LDA"; status = "partial"; reason = "binary linear discriminant; no multiclass or solver options" }
    @{ name = "DBSCAN"; category = "estimator"; target = "DBSCAN"; status = "partial"; reason = "eps/minPoints clustering; no metric or algorithm options" }
    @{ name = "GradientBoostingRegressor"; category = "estimator"; target = "GradientBoosting"; status = "partial"; reason = "regression stumps; no classifier, subsample, or loss options" }
    @{ name = "SGDClassifier"; category = "estimator"; target = "SVM"; status = "partial"; reason = "linear SVM trained by SGD; no kernel, multiclass, or loss selection" }
    @{ name = "MLPClassifier"; category = "estimator"; target = "Sequential"; status = "partial"; reason = "dense layers with manual forward/backward; no automatic solver or validation" }

    # Preprocessing
    @{ name = "StandardScaler"; category = "preprocessing"; target = "ZScoreScaler"; status = "partial"; reason = "1-D vectors only, population std; no per-feature 2-D fit or inverse_transform" }
    @{ name = "MinMaxScaler"; category = "preprocessing"; target = "MinMaxScaler"; status = "partial"; reason = "1-D vectors only; no feature_range or 2-D support" }
    @{ name = "RobustScaler"; category = "preprocessing"; target = "RobustScaler"; status = "implemented"; reason = "median/IQR scaling on 1-D vectors" }
    @{ name = "OneHotEncoder"; category = "preprocessing"; target = "OneHotEncoder"; status = "partial"; reason = "integer labels only; no unknown-category policy or sparse output" }
    @{ name = "LabelEncoder"; category = "preprocessing"; target = ""; status = "missing"; reason = "no string label encoder" }
    @{ name = "train_test_split"; category = "model_selection"; target = "DataLoader.trainValTestSplit"; status = "partial"; reason = "splits a Dataset into train/val/test ratios; no stratify, shuffle control, or raw arrays" }

    # Metrics
    @{ name = "accuracy_score"; category = "metrics"; target = "Metrics.accuracy"; status = "implemented"; reason = "label accuracy over the shared prefix" }
    @{ name = "precision_score"; category = "metrics"; target = "Metrics.precision"; status = "partial"; reason = "binary positive class only; no average modes" }
    @{ name = "recall_score"; category = "metrics"; target = "Metrics.recall"; status = "partial"; reason = "binary positive class only; no average modes" }
    @{ name = "f1_score"; category = "metrics"; target = "Metrics.f1"; status = "partial"; reason = "binary positive class only; no average modes" }
    @{ name = "confusion_matrix"; category = "metrics"; target = "Metrics.confusionMatrix"; status = "implemented"; reason = "actual x predicted integer matrix" }
    @{ name = "mean_absolute_error"; category = "metrics"; target = "MetricsExt.mae"; status = "implemented"; reason = "mean absolute error" }
    @{ name = "mean_squared_error"; category = "metrics"; target = "MetricsExt.meanSquaredError"; status = "implemented"; reason = "mean squared error" }
    @{ name = "root_mean_squared_error"; category = "metrics"; target = "MetricsExt.rmse"; status = "implemented"; reason = "root mean squared error" }
    @{ name = "r2_score"; category = "metrics"; target = "MetricsExt.r2Score"; status = "implemented"; reason = "coefficient of determination" }
    @{ name = "silhouette_score"; category = "metrics"; target = "KMeans.silhouette"; status = "partial"; reason = "method on a fitted KMeans, Euclidean distance; not a standalone metric function" }
    @{ name = "roc_auc_score"; category = "metrics"; target = ""; status = "missing"; reason = "no ROC/AUC helper" }
    @{ name = "log_loss"; category = "metrics"; target = ""; status = "missing"; reason = "cross-entropy exists as a loss, not as a probability-calibration metric" }

    # Model selection
    @{ name = "GridSearchCV"; category = "model_selection"; target = "GridSearchExt"; status = "partial"; reason = "scores string candidates with a callback; no cross-validation or parameter grids" }
    @{ name = "cross_val_score"; category = "model_selection"; target = "CrossValidation"; status = "partial"; reason = "fold indices and accuracy aggregation; no estimator/scorer integration" }
    @{ name = "KFold"; category = "model_selection"; target = "CrossValidation"; status = "partial"; reason = "contiguous folds; no shuffle or random state" }
)

# ---------------------------------------------------------------------------
# 3. Resolve each entry against the inventory.
# ---------------------------------------------------------------------------
$entries = [System.Collections.Generic.List[object]]::new()
foreach ($ref in $reference) {
    $target = $ref.target
    $status = $ref.status
    $file = $null
    $reason = $ref.reason

    if ($target -ne "") {
        if ($byName.ContainsKey($target)) {
            $file = $byName[$target].file
        } else {
            $status = "missing"
            $reason = "target '$target' is not declared in lib/tt/ml (was: $($ref.status))"
            $target = ""
        }
    }

    $entries.Add([ordered]@{
        name = $ref.name
        category = $ref.category
        status = $status
        target = if ($target -eq "") { $null } else { $target }
        file = $file
        reason = $reason
    })
}

$counts = [ordered]@{ total = $entries.Count; implemented = 0; partial = 0; missing = 0 }
foreach ($entry in $entries) {
    $counts[$entry.status] = $counts[$entry.status] + 1
}

$report = [ordered]@{
    generated = "scripts/gen-ml-coverage.ps1"
    reference_list = [ordered]@{
        source = "scikit-learn public API (curated subset)"
        count = $entries.Count
    }
    titrate_inventory = [ordered]@{
        files = $files.Count
        public_declarations = $inventory.Count
    }
    summary = $counts
    entries = $entries
    inventory = $inventory
}

$json = $report | ConvertTo-Json -Depth 10
Set-Content -LiteralPath $OutputPath -Value $json -Encoding utf8
Write-Host "Wrote $OutputPath"
Write-Host ("sklearn entries: {0} total, {1} implemented, {2} partial, {3} missing" -f $counts.total, $counts.implemented, $counts.partial, $counts.missing)
Write-Host ("Titrate inventory: {0} public declarations across {1} files" -f $inventory.Count, $files.Count)
